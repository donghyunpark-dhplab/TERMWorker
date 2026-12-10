//! Simulator rule sets (`.twsim`): the rule model, the file format, checking and
//! the JavaScript the rule table turns into.
//!
//! Mirrors `src/lib/simulator.ts` (782 lines):
//! - model and `new*` helpers: lines 9-116 (this file)
//! - `.twsim` parse/serialize: 118-228 (this file)
//! - text, hex and placeholders: 230-383 (`text`)
//! - validation / problems: 385-519 (`check`)
//! - summaries: 521-572 (`summary`)
//! - JavaScript generator: 574-782 (`generate`)
//!
//! [`io`] mirrors the `sim_file_*` commands of `src-tauri/src/commands.rs`.

use serde::Serialize;

use crate::msg::Msg;
use serde_json::Value;

mod check;
mod generate;
pub mod io;
mod summary;
mod text;

pub use check::{blocking, check, field_key, problem_map, Problem};
pub use generate::generate;
pub use summary::{action_msg, action_text, count_actions, summary, summary_msg, trigger_msg, trigger_text};
pub use text::{parse_send_hex, parse_text, pattern_bytes, Part};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PatternKind {
    Text,
    Char,
    Hex,
    Byte,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TriggerKind {
    Text,
    Char,
    Hex,
    Byte,
    Start,
}

impl TriggerKind {
    /// `TRIGGER_LABEL` of the TS.
    pub fn label(self) -> &'static str {
        match self {
            TriggerKind::Text => "Text",
            TriggerKind::Char => "Char",
            TriggerKind::Hex => "Hex bytes",
            TriggerKind::Byte => "Hex byte",
            TriggerKind::Start => "On start",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pattern {
    pub kind: PatternKind,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub value: String,
}

impl Trigger {
    /// The trigger as a pattern; `None` for "On start".
    pub fn pattern(&self) -> Option<Pattern> {
        let kind = match self.kind {
            TriggerKind::Text => PatternKind::Text,
            TriggerKind::Char => PatternKind::Char,
            TriggerKind::Hex => PatternKind::Hex,
            TriggerKind::Byte => PatternKind::Byte,
            TriggerKind::Start => return None,
        };
        Some(Pattern { kind, value: self.value.clone() })
    }
}

impl From<&Pattern> for Trigger {
    fn from(p: &Pattern) -> Trigger {
        let kind = match p.kind {
            PatternKind::Text => TriggerKind::Text,
            PatternKind::Char => TriggerKind::Char,
            PatternKind::Hex => TriggerKind::Hex,
            PatternKind::Byte => TriggerKind::Byte,
        };
        Trigger { kind, value: p.value.clone() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Until {
    Received,
    Stopped,
}

/// Serializes a number that may be missing like JSON.stringify does: whole
/// numbers without ".0".
mod num {
    use serde::Serializer;

    pub fn serialize<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            None => s.serialize_none(),
            Some(x) if x.fract() == 0.0 && x.abs() < 9.0e15 => s.serialize_i64(*x as i64),
            Some(x) => s.serialize_f64(*x),
        }
    }
}

/// One step of a rule. Numbers are `f64` so that a hand-edited `1.5` stays a
/// problem the checker reports, as in the TS; `None` is JSON `null`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    SendText {
        text: String,
    },
    SendHex {
        hex: String,
    },
    Sleep {
        #[serde(with = "num")]
        ms: Option<f64>,
    },
    Repeat {
        #[serde(with = "num")]
        count: Option<f64>,
        actions: Vec<Action>,
    },
    RepeatUntil {
        until: Until,
        pattern: Pattern,
        #[serde(with = "num")]
        max: Option<f64>,
        actions: Vec<Action>,
    },
    WaitFor {
        pattern: Pattern,
        #[serde(rename = "timeoutMs", with = "num")]
        timeout_ms: Option<f64>,
    },
    Log {
        text: String,
    },
    Stop,
}

impl Action {
    pub fn is_repeat(&self) -> bool {
        matches!(self, Action::Repeat { .. } | Action::RepeatUntil { .. })
    }

    /// The nested actions of a repeat.
    pub fn children(&self) -> &[Action] {
        match self {
            Action::Repeat { actions, .. } | Action::RepeatUntil { actions, .. } => actions,
            _ => &[],
        }
    }
}

/// The action kinds, for the "add action" menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionType {
    SendText,
    SendHex,
    Sleep,
    Repeat,
    RepeatUntil,
    WaitFor,
    Log,
    Stop,
}

impl ActionType {
    pub const ALL: [ActionType; 8] = [
        ActionType::SendText,
        ActionType::SendHex,
        ActionType::Sleep,
        ActionType::Repeat,
        ActionType::RepeatUntil,
        ActionType::WaitFor,
        ActionType::Log,
        ActionType::Stop,
    ];

    /// `ACTION_LABEL` of the TS.
    pub fn label(self) -> &'static str {
        match self {
            ActionType::SendText => "Send text",
            ActionType::SendHex => "Send hex",
            ActionType::Sleep => "Sleep",
            ActionType::Repeat => "Repeat N times",
            ActionType::RepeatUntil => "Repeat until",
            ActionType::WaitFor => "Wait for",
            ActionType::Log => "Log",
            ActionType::Stop => "Stop simulator",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IfRunning {
    Ignore,
    Queue,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub enabled: bool,
    pub trigger: Trigger,
    pub if_running: IfRunning,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimFile {
    pub version: u32,
    /// Log matches and sent bytes to the output panel.
    pub log: bool,
    pub rules: Vec<Rule>,
}

/// Inclusive ranges of the number fields.
pub const LIMIT_SLEEP_MS: (f64, f64) = (0.0, 86_400_000.0);
pub const LIMIT_COUNT: (f64, f64) = (1.0, 1_000_000.0);
pub const LIMIT_TIMEOUT_MS: (f64, f64) = (0.0, 86_400_000.0);
/// Repeats nest this deep at most: {i}, {j}, {k}.
pub const MAX_DEPTH: usize = 3;
pub(crate) const LOOP_VARS: [&str; 3] = ["i", "j", "k"];

/// Control character names a Char pattern accepts.
pub const CONTROL_CHARS: [(&str, u8); 23] = [
    ("NUL", 0x00),
    ("SOH", 0x01),
    ("STX", 0x02),
    ("ETX", 0x03),
    ("EOT", 0x04),
    ("ENQ", 0x05),
    ("ACK", 0x06),
    ("BEL", 0x07),
    ("BS", 0x08),
    ("TAB", 0x09),
    ("LF", 0x0a),
    ("CR", 0x0d),
    ("DLE", 0x10),
    ("DC1", 0x11),
    ("XON", 0x11),
    ("DC3", 0x13),
    ("XOFF", 0x13),
    ("NAK", 0x15),
    ("SYN", 0x16),
    ("ETB", 0x17),
    ("CAN", 0x18),
    ("ESC", 0x1b),
    ("DEL", 0x7f),
];

/// The first name listed for a control code (DC1, not XON).
pub(crate) fn control_name(code: u8) -> Option<&'static str> {
    CONTROL_CHARS.iter().find(|(_, c)| *c == code).map(|(n, _)| *n)
}

pub(crate) fn control_code(name: &str) -> Option<u8> {
    CONTROL_CHARS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

// ------------------------------------------------------------------ new things

pub fn new_file() -> SimFile {
    SimFile { version: 1, log: true, rules: Vec::new() }
}

pub fn new_rule() -> Rule {
    Rule {
        enabled: true,
        trigger: Trigger { kind: TriggerKind::Text, value: String::new() },
        if_running: IfRunning::Ignore,
        actions: Vec::new(),
    }
}

fn text_pattern() -> Pattern {
    Pattern { kind: PatternKind::Text, value: String::new() }
}

pub fn new_action(t: ActionType) -> Action {
    match t {
        ActionType::SendText => Action::SendText { text: String::new() },
        ActionType::SendHex => Action::SendHex { hex: String::new() },
        ActionType::Sleep => Action::Sleep { ms: Some(100.0) },
        ActionType::Repeat => Action::Repeat { count: Some(10.0), actions: Vec::new() },
        ActionType::RepeatUntil => {
            Action::RepeatUntil { until: Until::Received, pattern: text_pattern(), max: None, actions: Vec::new() }
        }
        ActionType::WaitFor => Action::WaitFor { pattern: text_pattern(), timeout_ms: Some(1000.0) },
        ActionType::Log => Action::Log { text: String::new() },
        ActionType::Stop => Action::Stop,
    }
}

// ------------------------------------------------------------------ the file

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object().and_then(|o| o.get(key))
}

fn str_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

/// `num()` of the TS: null stays null, a finite number is kept, anything else
/// (also missing) is the default.
fn num_of(v: Option<&Value>, default: Option<f64>) -> Option<f64> {
    match v {
        Some(Value::Null) => None,
        Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).or(default),
        _ => default,
    }
}

fn read_pattern(v: Option<&Value>) -> Pattern {
    let Some(v) = v else { return text_pattern() };
    let kind = match get(v, "kind").and_then(Value::as_str) {
        Some("char") => PatternKind::Char,
        Some("hex") => PatternKind::Hex,
        Some("byte") => PatternKind::Byte,
        _ => PatternKind::Text,
    };
    Pattern { kind, value: str_of(get(v, "value")) }
}

/// `JSON.stringify(x)` of a possibly missing value ("undefined" when missing).
fn js_json(v: Option<&Value>) -> String {
    v.map_or_else(|| "undefined".to_string(), |v| v.to_string())
}

fn read_actions(v: Option<&Value>, at: &str) -> Result<Vec<Action>, Msg> {
    match v.and_then(Value::as_array) {
        Some(list) => list.iter().enumerate().map(|(i, a)| read_action(a, &format!("{at}.{}", i + 1))).collect(),
        None => Ok(Vec::new()),
    }
}

fn read_action(v: &Value, at: &str) -> Result<Action, Msg> {
    let ty = get(v, "type");
    Ok(match ty.and_then(Value::as_str) {
        Some("sendText") => Action::SendText { text: str_of(get(v, "text")) },
        Some("sendHex") => Action::SendHex { hex: str_of(get(v, "hex")) },
        Some("sleep") => Action::Sleep { ms: num_of(get(v, "ms"), Some(0.0)) },
        Some("repeat") => {
            Action::Repeat { count: num_of(get(v, "count"), Some(1.0)), actions: read_actions(get(v, "actions"), at)? }
        }
        Some("repeatUntil") => Action::RepeatUntil {
            until: if get(v, "until").and_then(Value::as_str) == Some("stopped") {
                Until::Stopped
            } else {
                Until::Received
            },
            pattern: read_pattern(get(v, "pattern")),
            max: num_of(get(v, "max"), None),
            actions: read_actions(get(v, "actions"), at)?,
        },
        Some("waitFor") => Action::WaitFor {
            pattern: read_pattern(get(v, "pattern")),
            timeout_ms: num_of(get(v, "timeoutMs"), Some(1000.0)),
        },
        Some("log") => Action::Log { text: str_of(get(v, "text")) },
        Some("stop") => Action::Stop,
        _ => return Err(Msg::new("model.sim_unknown_action").with("at", at).with("type", js_json(ty))),
    })
}

/// A `.twsim` file's text to rules. The error says what is wrong. (The text of a
/// JSON syntax error is serde_json's, not the JavaScript engine's.)
pub fn parse_sim_file(text: &str) -> Result<SimFile, Msg> {
    let data: Value =
        serde_json::from_str(text).map_err(|e| Msg::new("model.not_sim_json").with("reason", e.to_string()))?;
    let rules = get(&data, "rules").and_then(Value::as_array);
    let Some(rules) = rules else { return Err(Msg::new("model.not_sim_rules")) };
    let version = get(&data, "version");
    if version.and_then(Value::as_f64) != Some(1.0) {
        return Err(Msg::new("model.sim_version").with("version", js_json(version)));
    }
    let mut out = Vec::new();
    for (i, x) in rules.iter().enumerate() {
        let t = get(x, "trigger");
        let kind = match t.and_then(|t| get(t, "kind")).and_then(Value::as_str) {
            Some("char") => TriggerKind::Char,
            Some("hex") => TriggerKind::Hex,
            Some("byte") => TriggerKind::Byte,
            Some("start") => TriggerKind::Start,
            _ => TriggerKind::Text,
        };
        let value = if kind == TriggerKind::Start { String::new() } else { str_of(t.and_then(|t| get(t, "value"))) };
        let mut actions = Vec::new();
        if let Some(list) = get(x, "actions").and_then(Value::as_array) {
            for (j, a) in list.iter().enumerate() {
                actions.push(read_action(a, &format!("#{}.{}", i + 1, j + 1))?);
            }
        }
        out.push(Rule {
            enabled: get(x, "enabled") != Some(&Value::Bool(false)),
            trigger: Trigger { kind, value },
            if_running: if get(x, "ifRunning").and_then(Value::as_str) == Some("queue") {
                IfRunning::Queue
            } else {
                IfRunning::Ignore
            },
            actions,
        });
    }
    Ok(SimFile { version: 1, log: get(&data, "log") != Some(&Value::Bool(false)), rules: out })
}

/// Rules to the `.twsim` text: JSON, indented, a final newline.
pub fn serialize_sim_file(f: &SimFile) -> String {
    let mut clean = f.clone();
    clean.version = 1;
    for r in &mut clean.rules {
        if r.trigger.kind == TriggerKind::Start {
            r.trigger.value.clear();
        }
    }
    let mut s = serde_json::to_string_pretty(&clean).expect("rules serialize");
    s.push('\n');
    s
}

/// JavaScript's `\s` (the Unicode White_Space characters plus the BOM).
pub fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// `String.prototype.trim`.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

pub(crate) fn hex2(b: u8) -> String {
    format!("{b:02X}")
}

/// A number as JavaScript prints it in a template string.
pub(crate) fn js_num(v: f64) -> String {
    if v == 0.0 {
        "0".to_string()
    } else if v.fract() == 0.0 && v.abs() < 1e21 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

pub(crate) fn js_opt_num(v: Option<f64>) -> String {
    v.map_or_else(|| "?".to_string(), js_num)
}
