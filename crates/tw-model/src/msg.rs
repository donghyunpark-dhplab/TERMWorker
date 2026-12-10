//! Messages the model makes for people to read, as data: an id and values (the same idea as `tw_core::Msg`,
//! kept here because the model has no dependency on the core).
//!
//! A problem of a simulator rule, the words of a rule's "Do" column, a reason a `.twsim` file cannot be
//! used: each is a [`Msg`]. The host looks the id up in its own dictionary and fills the `{name}` values
//! in ([`Msg::render`]); [`EN`] is the English table ([`Msg::english`]), which the tests, the generated
//! script's comments and the 0.3.2 host use.
//!
//! A value is plain text (a path, what the user typed) or another message. Text is never scanned for
//! `{name}` again, so a value may hold braces (`{rx[0]}`).

/// One value of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Text(String),
    Msg(Msg),
}

impl From<String> for Arg {
    fn from(s: String) -> Self {
        Arg::Text(s)
    }
}

impl From<&str> for Arg {
    fn from(s: &str) -> Self {
        Arg::Text(s.to_string())
    }
}

impl From<Msg> for Arg {
    fn from(m: Msg) -> Self {
        Arg::Msg(m)
    }
}

/// A message: the id of a text and the values for its `{name}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub id: &'static str,
    pub args: Vec<(&'static str, Arg)>,
}

impl Msg {
    pub fn new(id: &'static str) -> Self {
        Msg { id, args: Vec::new() }
    }

    /// Text that is not made by the model (what the user typed, an OS error text): shown as it is.
    pub fn text(text: impl Into<String>) -> Self {
        Msg::new("model.text").with("text", text.into())
    }

    pub fn with(mut self, name: &'static str, value: impl Into<Arg>) -> Self {
        self.args.push((name, value.into()));
        self
    }

    /// Adds a printable value (a number, a path).
    pub fn with_str(self, name: &'static str, value: impl std::fmt::Display) -> Self {
        self.with(name, value.to_string())
    }

    /// The message in English.
    pub fn english(&self) -> String {
        self.render(&|id| template(id))
    }

    /// The message with `lookup` giving the template of an id (the host's dictionary). A missing id shows as itself.
    pub fn render(&self, lookup: &dyn Fn(&str) -> Option<String>) -> String {
        let template = lookup(self.id).unwrap_or_else(|| self.id.to_string());
        let values: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(k, v)| {
                let text = match v {
                    Arg::Text(t) => t.clone(),
                    Arg::Msg(m) => m.render(lookup),
                };
                (*k, text)
            })
            .collect();
        fill(&template, &values)
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.english())
    }
}

impl std::error::Error for Msg {}

impl From<Msg> for String {
    fn from(m: Msg) -> String {
        m.english()
    }
}

/// `Result` of the model's calls that can fail with a message.
pub type MsgResult<T> = Result<T, Msg>;

/// The English template of `id`.
pub fn template(id: &str) -> Option<String> {
    EN.iter().find(|(k, _)| *k == id).map(|(_, v)| (*v).to_string())
}

/// One pass over `template`: a value that holds `{x}` is not scanned again. A placeholder without a value stays.
fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match values.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The reason a file could not be read or written.
pub fn file_reason(e: &std::io::Error) -> Msg {
    match e.kind() {
        std::io::ErrorKind::NotFound => Msg::new("model.file_not_found"),
        std::io::ErrorKind::PermissionDenied => Msg::new("model.permission_denied"),
        _ => Msg::text(e.to_string()),
    }
}

/// Every message id of the model with its English text. A literal brace in a text comes in as a value
/// (`{open}`), so the templates never need an escape.
pub const EN: &[(&str, &str)] = &[
    ("model.text", "{text}"),
    ("model.file_not_found", "file not found"),
    ("model.permission_denied", "permission denied"),
    // ---- files
    ("model.read_failed", "Cannot read {path}: {reason}"),
    ("model.write_failed", "Cannot write {path}: {reason}"),
    ("model.replace_failed", "Cannot replace {path}: {reason}"),
    ("model.not_sim_file", "Not a simulator file: {path}"),
    ("model.not_sim_json", "Not a simulator file (JSON): {reason}"),
    ("model.not_sim_rules", "Not a simulator file: no \"rules\" list"),
    ("model.sim_version", "Simulator file version {version} is not supported (this TermWorker reads version 1)"),
    ("model.sim_unknown_action", "Action {at}: unknown type {type}"),
    ("model.open_failed", "{path}\n\n{reason}"),
    ("model.fix_rules_first", "Fix the rules first.\n\n{reason}"),
    ("model.rule_problem", "Rule #{n}: {problem}"),
    ("model.corrupt", "{path} is corrupt ({why}); kept as {backup}"),
    ("model.corrupt_no_backup", "{path} is corrupt ({why}); could not back it up: {reason}"),
    ("model.corrupt_short", "{path} is corrupt: {reason}"),
    ("model.not_json_object", "not a JSON object"),
    // ---- why Start is not possible
    ("model.cannot_problem", "A rule has a problem: fix the fields marked in red"),
    ("model.cannot_problems", "{n} problems: fix the fields marked in red"),
    ("model.cannot_no_rule", "Add a rule first"),
    ("model.cannot_not_connected", "The tab is not connected"),
    // ---- connection checks
    ("model.v_serial_port", "Select a serial port."),
    ("model.v_baud_rate", "Enter a valid baud rate."),
    ("model.v_host", "Enter a host name or IP address."),
    ("model.v_user", "Enter a user name."),
    ("model.v_key_file", "Choose a private key file."),
    ("model.v_port", "Port must be between 1 and 65535."),
    // ---- text, hex and placeholders of a rule
    (
        "model.sim_placeholder_unknown",
        "Unknown placeholder {text}. Use {examples} or {last} (write {open2} for a \"{open}\")",
    ),
    ("model.sim_backslash_end", "A \\ at the end: write \\\\ for a backslash"),
    ("model.sim_hex_escape", "\\x needs two hex digits, e.g. \\x1B"),
    ("model.sim_unknown_escape", "Unknown escape \\{char}. Use \\r \\n \\t \\0 \\xNN or \\\\"),
    ("model.sim_brace_unclosed", "A \"{open}\" without \"{close}\": write {open2} for a \"{open}\""),
    ("model.sim_brace_unpaired", "A \"{brace}\" without its pair"),
    ("model.sim_any_byte_in_send", "?? (any byte) only works in patterns, not in what is sent"),
    ("model.sim_send_not_hex", "\"{text}\" is not hex bytes, e.g. 01 0A FF"),
    ("model.sim_send_hex_empty", "Enter the bytes to send, e.g. 06 or {example}"),
    ("model.sim_pattern_hex_empty", "Enter hex bytes, e.g. AA 55 ?? 01 (?? is any byte)"),
    ("model.sim_pattern_not_hex", "\"{text}\" is not hex bytes (?? is any byte)"),
    ("model.sim_match_text_empty", "Enter the text to match, e.g. AT\\r"),
    ("model.sim_char_name", "One character, or a control character name: ACK, NAK, ENQ, STX, ETX, CR, LF, ESC…"),
    ("model.sim_one_byte", "One byte in hex, e.g. 05 or 0x05"),
    // ---- checks of a rule
    ("model.sim_enter_ms", "Enter a time in ms"),
    ("model.sim_enter_timeout", "Enter a timeout in ms (0: no limit)"),
    ("model.sim_enter_count", "Enter how many times"),
    ("model.sim_whole_ms", "A time in ms is a whole number"),
    ("model.sim_whole_timeout", "A timeout in ms (0: no limit) is a whole number"),
    ("model.sim_whole_count", "How many times is a whole number"),
    ("model.sim_whole_max", "At most how many times is a whole number"),
    ("model.sim_between", "Between {min} and {max}"),
    ("model.sim_loop_outside", "{name} is the repeat number: use it inside a Repeat"),
    ("model.sim_loop_depth_one", "{name} needs {n} nested repeats here (there is 1)"),
    ("model.sim_loop_depth", "{name} needs {n} nested repeats here (there are {depth})"),
    ("model.sim_rx_empty", "Nothing has been received here (On start): {rx} is empty. Add a Wait for first"),
    ("model.sim_rx_range", "{place} is out of range: rx has {bytes} here (0 to {last}, or -1 to -{len})"),
    ("model.sim_one_byte_count", "1 byte"),
    ("model.sim_n_bytes", "{n} bytes"),
    ("model.sim_enter_message", "Enter a message"),
    ("model.sim_enter_send_text", "Enter the text to send, e.g. OK\\r\\n"),
    ("model.sim_nest_max", "Repeats nest at most {max} deep ({vars})"),
    // ---- the Do column
    ("model.sum_on_start", "On start"),
    ("model.sum_send", "Send \"{text}\""),
    ("model.sum_send_hex", "Send {hex}"),
    ("model.sum_sleep", "Sleep {ms} ms"),
    ("model.sum_repeat", "Repeat {count}× [{inner}]"),
    ("model.sum_repeat_until", "Repeat until {cond}{max} [{inner}]"),
    ("model.sum_stopped", "stopped"),
    ("model.sum_received", "{pattern} received"),
    ("model.sum_max", ", max {n}"),
    ("model.sum_wait", "Wait for {pattern}{timeout}"),
    ("model.sum_timeout", " ({n} ms)"),
    ("model.sum_log", "Log \"{text}\""),
    ("model.sum_stop", "Stop simulator"),
    ("model.sum_nothing", "Nothing"),
    ("model.sum_join", "{a} · {b}"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every id written in the model's code is in the table, and every id of the table is used.
    #[test]
    fn the_table_and_the_code_agree() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut used = std::collections::BTreeSet::new();
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap();
            let text =
                if f.ends_with("msg.rs") { text.split("pub const EN").next().unwrap().to_string() } else { text };
            let mut rest = text.as_str();
            while let Some(i) = rest.find("\"model.") {
                let after = &rest[i + 1..];
                let end = after.find('"').unwrap();
                used.insert(after[..end].to_string());
                rest = &after[end..];
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for (k, _) in EN {
            assert!(seen.insert(k.to_string()), "{k} twice");
        }
        let unknown: Vec<_> = used.difference(&seen).collect();
        assert!(unknown.is_empty(), "ids used but not in EN: {unknown:?}");
        let unused: Vec<_> = seen.difference(&used).collect();
        assert!(unused.is_empty(), "ids in EN but never used: {unused:?}");
    }
}
