//! The JavaScript a rule table turns into (`simulator.ts` lines 574-782): what
//! Start runs and "Export as script" saves. The output must equal the TS
//! generator's byte for byte.

use super::check::{blocking, check};
use super::summary::{normalize_hex, pattern_text, summary, trigger_text};
use super::text::{parse_send_hex, parse_text, pattern_bytes, text_bytes, Part};
use super::{control_name, hex2, js_num, Action, Pattern, PatternKind, SimFile, TriggerKind, Until, LOOP_VARS};
use crate::msg::Msg;

/// A string literal; control characters as `\xNN`.
fn js(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || ('\u{7f}'..='\u{9f}').contains(&c) => {
                out.push_str(&format!("\\x{:02X}", c as u32))
            }
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Text that goes into a `//` comment.
fn comment(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect()
}

/// JavaScript for a (checked) pattern.
fn pattern_js(p: &Pattern) -> Result<String, Msg> {
    match p.kind {
        PatternKind::Text => {
            let parts = parse_text(&p.value, false)?;
            if parts.iter().all(|x| matches!(x, Part::Str(_))) {
                let joined: String = parts.iter().map(|x| if let Part::Str(s) = x { s.as_str() } else { "" }).collect();
                return Ok(js(&joined));
            }
            let bytes: Vec<String> = text_bytes(&parts).into_iter().map(|b| format!("0x{}", hex2(b))).collect();
            Ok(format!("[{}]", bytes.join(", ")))
        }
        PatternKind::Char => {
            let bytes = pattern_bytes(p)?;
            let code = bytes[0].unwrap_or(0);
            if bytes.len() == 1 && (code < 0x20 || code == 0x7f) {
                return Ok(format!("0x{} /* {} */", hex2(code), control_name(code).unwrap_or("control")));
            }
            let mut it = p.value.chars();
            Ok(match (it.next(), it.next()) {
                (Some(c), None) => js(&c.to_string()),
                _ => js(&char::from(code).to_string()),
            })
        }
        PatternKind::Hex => Ok(format!("sim.hex({})", js(&normalize_hex(&p.value)))),
        PatternKind::Byte => {
            let b = pattern_bytes(p)?;
            Ok(format!("0x{}", hex2(b[0].unwrap_or(0))))
        }
    }
}

fn loop_js(depth: usize, add: i64) -> String {
    let v = LOOP_VARS[depth];
    if add == 0 {
        v.to_string()
    } else {
        format!("{v} {} {}", if add < 0 { "-" } else { "+" }, add.abs())
    }
}

fn rx_js(p: &Part) -> String {
    match p {
        Part::Rx => "rx".to_string(),
        Part::RxAt(n) => format!("sim.at(rx, {n})"),
        Part::RxSlice(a, None) => format!("rx.slice({})", a.unwrap_or(0)),
        Part::RxSlice(a, Some(b)) => format!("rx.slice({}, {b})", a.unwrap_or(0)),
        _ => unreachable!("not rx"),
    }
}

fn uses_rx(parts: &[Part]) -> bool {
    parts.iter().any(|p| matches!(p, Part::Rx | Part::RxAt(_) | Part::RxSlice(..)))
}

/// What a Send text sends: a string literal when nothing varies.
fn send_text_js(parts: &[Part]) -> String {
    if let [Part::Str(s)] = parts {
        return js(s);
    }
    let items: Vec<String> = parts
        .iter()
        .map(|p| match p {
            Part::Str(s) => js(s),
            Part::Byte(b) => format!("0x{}", hex2(*b)),
            Part::Loop { depth, add } => format!("String({})", loop_js(*depth, *add)),
            _ => rx_js(p),
        })
        .collect();
    format!("sim.cat({})", items.join(", "))
}

fn send_hex_js(parts: &[Part]) -> String {
    if parts.iter().all(|p| matches!(p, Part::Byte(_))) {
        let items: Vec<String> = parts
            .iter()
            .map(|p| if let Part::Byte(b) = p { format!("0x{}", hex2(*b)) } else { String::new() })
            .collect();
        return format!("[{}]", items.join(", "));
    }
    let items: Vec<String> = parts
        .iter()
        .map(|p| match p {
            Part::Byte(b) => format!("0x{}", hex2(*b)),
            Part::Loop { depth, add } => loop_js(*depth, *add),
            _ => rx_js(p),
        })
        .collect();
    format!("sim.cat({})", items.join(", "))
}

/// Log: numbers in decimal, received bytes in hex.
fn log_js(parts: &[Part]) -> String {
    let items: Vec<String> = parts
        .iter()
        .map(|p| match p {
            Part::Str(s) => js(s),
            Part::Byte(b) => js(&char::from(*b).to_string()),
            Part::Loop { depth, add } => format!("String({})", loop_js(*depth, *add)),
            Part::RxAt(_) => format!("hex([{}])", rx_js(p)),
            _ => format!("hex({})", rx_js(p)),
        })
        .collect();
    items.join(" + ")
}

fn parts_of(text: &str) -> Result<Vec<Part>, Msg> {
    parse_text(text, true)
}

/// Does any action use `{rx}`?
fn needs_rx(list: &[Action]) -> Result<bool, Msg> {
    for a in list {
        let hit = match a {
            Action::SendText { text } | Action::Log { text } => uses_rx(&parts_of(text)?),
            Action::SendHex { hex } => uses_rx(&parse_send_hex(hex)?),
            _ if a.is_repeat() => needs_rx(a.children())?,
            _ => false,
        };
        if hit {
            return Ok(true);
        }
    }
    Ok(false)
}

fn has_wait(list: &[Action]) -> bool {
    list.iter().any(|a| matches!(a, Action::WaitFor { .. }) || (a.is_repeat() && has_wait(a.children())))
}

#[derive(Default)]
struct Lines(Vec<String>);

impl Lines {
    fn push(&mut self, indent: usize, line: &str) {
        self.0.push(if line.is_empty() { String::new() } else { format!("{}{line}", "  ".repeat(indent)) });
    }
}

struct Ctx {
    rx: bool,
    latches: usize,
}

fn plural(n: Option<f64>, one: &str) -> String {
    let count = n.map_or_else(|| "?".to_string(), js_num);
    format!("{count} {one}{}", if n == Some(1.0) { "" } else { "s" })
}

fn emit(list: &[Action], out: &mut Lines, indent: usize, depth: usize, ctx: &mut Ctx) -> Result<(), Msg> {
    for a in list {
        match a {
            Action::SendText { text } => out.push(indent, &format!("m.send({});", send_text_js(&parts_of(text)?))),
            Action::SendHex { hex } => out.push(indent, &format!("m.send({});", send_hex_js(&parse_send_hex(hex)?))),
            Action::Sleep { ms } => {
                out.push(indent, &format!("await sim.sleep({});", ms.map_or_else(|| "null".to_string(), js_num)))
            }
            Action::Log { text } => out.push(indent, &format!("m.log({});", log_js(&parts_of(text)?))),
            Action::Stop => {
                out.push(indent, "sim.stop();");
                out.push(indent, "return;");
            }
            Action::WaitFor { pattern, timeout_ms } => {
                let opts = match timeout_ms {
                    Some(t) if *t != 0.0 && !t.is_nan() => format!(", {{ timeout: {} }}", js_num(*t)),
                    _ => String::new(),
                };
                out.push(
                    indent,
                    &format!("{}await sim.waitFor({}{opts});", if ctx.rx { "rx = " } else { "" }, pattern_js(pattern)?),
                );
            }
            Action::Repeat { .. } | Action::RepeatUntil { .. } => {
                let v = LOOP_VARS[depth];
                let mut latch: Option<String> = None;
                let mut cond;
                match a {
                    Action::Repeat { count, .. } => {
                        out.push(indent, &format!("// Repeat {}", plural(*count, "time")));
                        cond = format!("{v} < {}", count.map_or_else(|| "null".to_string(), js_num));
                    }
                    Action::RepeatUntil { until, pattern, max, .. } => {
                        let max_on = max.filter(|m| *m != 0.0 && !m.is_nan());
                        let max_note =
                            max_on.map_or_else(String::new, |m| format!(" (at most {})", plural(Some(m), "time")));
                        if *until == Until::Received {
                            ctx.latches += 1;
                            let name = format!("until{}", ctx.latches);
                            out.push(
                                indent,
                                &format!("// Repeat until {} is received{max_note}", comment(&pattern_text(pattern))),
                            );
                            out.push(indent, &format!("const {name} = sim.latch({});", pattern_js(pattern)?));
                            cond = format!("!{name}.hit");
                            latch = Some(name);
                        } else {
                            out.push(indent, &format!("// Repeat until the simulator is stopped{max_note}"));
                            cond = "sim.running".to_string();
                        }
                        if let Some(m) = max_on {
                            cond.push_str(&format!(" && {v} < {}", js_num(m)));
                        }
                    }
                    _ => unreachable!(),
                }
                out.push(indent, &format!("for (let {v} = 0; {cond}; {v}++) {{"));
                emit(a.children(), out, indent + 1, depth + 1, ctx)?;
                out.push(indent + 1, "await sim.yield();");
                out.push(indent, "}");
                if let Some(l) = latch {
                    out.push(indent, &format!("{l}.cancel();"));
                }
            }
        }
    }
    Ok(())
}

/// The rules as a script: what Start runs and Export as script saves. The
/// rules must be free of problems (`check`); an error otherwise.
pub fn generate(f: &SimFile, name: &str) -> Result<String, Msg> {
    let problems = blocking(f, &check(f));
    if let Some(p) = problems.first() {
        return Err(Msg::new("model.rule_problem").with_str("n", p.rule + 1).with("problem", p.message.clone()));
    }
    let mut out = Lines::default();
    out.push(0, "/// <reference path=\"termworker.d.ts\" />");
    out.push(0, &format!("// {}", comment(name)));
    out.push(0, "// Made by TermWorker from a simulator rule table. Rules are tried from the top;");
    out.push(0, "// only the first rule that matches the end of the received bytes runs, and the");
    out.push(0, "// bytes it matched are used up. Repeats yield once per turn so that other rules");
    out.push(0, "// and Stop keep working.");
    out.push(0, "");
    out.push(0, "if (!tab) throw new Error(\"Run this from the tab of the port to simulate a device on\");");
    out.push(0, &format!("const sim = tab.simulator({{ log: {} }});", f.log));
    let mut auto = 0;
    for (r, rule) in f.rules.iter().enumerate() {
        let n = r + 1;
        let t = &rule.trigger;
        out.push(0, "");
        let when = if t.kind == TriggerKind::Start {
            "On start".to_string()
        } else {
            format!("When received {} ({})", comment(&trigger_text(t)), t.kind.label())
        };
        if !rule.enabled {
            out.push(0, &format!("// #{n}  (disabled) {when}: {}", comment(&summary(&rule.actions))));
            continue;
        }
        let queue = rule.if_running == super::IfRunning::Queue;
        out.push(0, &format!("// #{n}  {when}{}", if queue { "; if still running: queue" } else { "" }));
        let mut opts: Vec<String> = Vec::new();
        if queue {
            opts.push("ifRunning: \"queue\"".into());
        }
        if n != auto + 1 {
            opts.push(format!("rule: {n}"));
        }
        auto = n;
        let head = match t.pattern() {
            None => "sim.onStart(".to_string(),
            Some(p) => format!("sim.on({}, ", pattern_js(&p)?),
        };
        let mut ctx = Ctx { rx: needs_rx(&rule.actions)?, latches: 0 };
        out.push(0, &format!("{head}async (m) => {{"));
        if ctx.rx {
            out.push(1, &format!("{} rx = m.bytes;", if has_wait(&rule.actions) { "let" } else { "const" }));
        }
        if rule.actions.is_empty() {
            out.push(1, "// nothing to do: the match is only counted");
        }
        emit(&rule.actions, &mut out, 1, 0, &mut ctx)?;
        let tail = if opts.is_empty() { String::new() } else { format!(", {{ {} }}", opts.join(", ")) };
        out.push(0, &format!("}}{tail});"));
    }
    out.push(0, "");
    out.push(0, "await sim.run();");
    Ok(format!("{}\n", out.0.join("\n")))
}
