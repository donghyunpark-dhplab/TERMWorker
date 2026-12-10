//! Ports of the 0.3.2 `simgen-test.mts` script (removed with the Tauri app): checker, file round trip, summary,
//! `tests/sim_fixtures/*.twsim` must equal the `.js` made by the TS generator.

use std::fs;
use std::path::PathBuf;

use tw_model::sim::*;

fn rule(trigger: Trigger, actions: Vec<Action>) -> Rule {
    Rule { trigger, actions, ..new_rule() }
}
fn file(rules: Vec<Rule>) -> SimFile {
    SimFile { rules, ..new_file() }
}
fn text(v: &str) -> Pattern {
    Pattern { kind: PatternKind::Text, value: v.into() }
}
fn hexp(v: &str) -> Pattern {
    Pattern { kind: PatternKind::Hex, value: v.into() }
}
fn trig(kind: TriggerKind, v: &str) -> Trigger {
    Trigger { kind, value: v.into() }
}
fn t(v: &str) -> Trigger {
    trig(TriggerKind::Text, v)
}
fn start() -> Trigger {
    trig(TriggerKind::Start, "")
}
fn send_text(s: &str) -> Action {
    Action::SendText { text: s.into() }
}
fn send_hex(s: &str) -> Action {
    Action::SendHex { hex: s.into() }
}
fn repeat(count: f64, actions: Vec<Action>) -> Action {
    Action::Repeat { count: Some(count), actions }
}
fn sleep(ms: Option<f64>) -> Action {
    Action::Sleep { ms }
}
fn wait(p: Pattern, timeout: f64) -> Action {
    Action::WaitFor { pattern: p, timeout_ms: Some(timeout) }
}
fn until(u: Until, p: Pattern, max: Option<f64>) -> Action {
    Action::RepeatUntil { until: u, pattern: p, max, actions: vec![] }
}

/// Problems as "rule/path/field: message" (path "-" for the trigger).
fn problems(f: &SimFile) -> Vec<String> {
    check(f)
        .iter()
        .map(|p| {
            let path = p
                .path
                .as_ref()
                .map_or("-".to_string(), |x| x.iter().map(usize::to_string).collect::<Vec<_>>().join("."));
            format!("{}/{}/{}: {}", p.rule, path, p.field, p.message)
        })
        .collect()
}
fn heads(p: &[String]) -> Vec<&str> {
    p.iter().map(|x| x.split(':').next().unwrap()).collect()
}

#[test]
fn a_good_rule_has_no_problems() {
    assert!(problems(&file(vec![rule(t("AT\\r"), vec![send_text("OK\\r\\n")])])).is_empty());
}

#[test]
fn empty_and_bad_patterns() {
    let p = problems(&file(vec![
        rule(t(""), vec![]),
        rule(trig(TriggerKind::Hex, "AA 5"), vec![]),
        rule(trig(TriggerKind::Hex, "AA GG"), vec![]),
        rule(trig(TriggerKind::Byte, "123"), vec![]),
        rule(trig(TriggerKind::Char, "AB"), vec![]),
        rule(trig(TriggerKind::Char, "ack"), vec![]),
        rule(t("A\\q"), vec![]),
        rule(t("\\x4"), vec![]),
        rule(start(), vec![]),
    ]));
    assert_eq!(p.len(), 7, "{p:#?}");
    let want = [
        "0/-/trigger: Enter the text",
        "1/-/trigger: \"5\" is not hex",
        "2/-/trigger: \"GG\" is not hex",
        "3/-/trigger: One byte",
        "4/-/trigger: One character",
        "6/-/trigger: Unknown escape \\q",
        "7/-/trigger: \\x needs two hex digits",
    ];
    for (got, start) in p.iter().zip(want) {
        assert!(got.starts_with(start), "{got} does not start with {start}");
    }
}

#[test]
fn send_hex_and_placeholders() {
    let p = problems(&file(vec![rule(
        trig(TriggerKind::Hex, "AA ?? 01"),
        vec![
            send_hex("01 {rx[2]} {rx[-3]} {rx[1:]} {rx}"),
            send_hex("{rx[3]}"),
            send_hex("{rx[-4]}"),
            send_hex("01 ??"),
            send_hex(""),
            send_hex("{x}"),
            send_text("{rx"),
            send_text("{{rx}"),
            send_text(""),
        ],
    )]));
    assert_eq!(heads(&p), ["0/1/hex", "0/2/hex", "0/3/hex", "0/4/hex", "0/5/hex", "0/6/text", "0/8/text"], "{p:#?}");
    assert!(p[0].contains("{rx[3]} is out of range: rx has 3 bytes"), "{}", p[0]);
}

#[test]
fn loop_variables_only_inside_repeats_and_nesting() {
    let deep = repeat(1.0, vec![repeat(1.0, vec![repeat(1.0, vec![repeat(1.0, vec![])])])]);
    let p = problems(&file(vec![rule(
        t("X"),
        vec![
            send_text("{i}"),
            repeat(2.0, vec![send_hex("{i} {j}")]),
            repeat(2.0, vec![repeat(2.0, vec![send_hex("{i-1} {j+2}")])]),
            deep,
        ],
    )]));
    assert_eq!(heads(&p), ["0/0/text", "0/1.0/hex", "0/3.0.0.0/type"], "{p:#?}");
}

#[test]
fn number_ranges() {
    let p = problems(&file(vec![rule(
        t("X"),
        vec![
            sleep(Some(-1.0)),
            sleep(Some(86_400_001.0)),
            sleep(Some(1.5)),
            sleep(None),
            sleep(Some(0.0)),
            repeat(0.0, vec![]),
            repeat(1_000_001.0, vec![]),
            until(Until::Stopped, text(""), None),
            until(Until::Stopped, text(""), Some(0.0)),
            until(Until::Received, text(""), Some(5.0)),
            wait(text("ok"), 0.0),
            wait(hexp(""), -5.0),
        ],
    )]));
    assert_eq!(
        heads(&p),
        [
            "0/0/ms",
            "0/1/ms",
            "0/2/ms",
            "0/3/ms",
            "0/5/count",
            "0/6/count",
            "0/8/max",
            "0/9/pattern",
            "0/11/pattern",
            "0/11/timeoutMs"
        ],
        "{p:#?}"
    );
    assert_eq!(p[1], "0/1/ms: Between 0 and 86,400,000");
    assert_eq!(p[2], "0/2/ms: A time in ms is a whole number");
    assert_eq!(p[3], "0/3/ms: Enter a time in ms");
}

#[test]
fn rx_follows_wait_for_also_in_loops_and_on_start_has_none() {
    let p = problems(&file(vec![
        rule(start(), vec![send_hex("{rx}"), wait(text("ab"), 0.0), send_hex("{rx[1]} {rx[-2]}"), send_hex("{rx[2]}")]),
        rule(
            t("abc"),
            // the first turn has 3 bytes, the next ones 1: the length is unknown
            vec![
                repeat(2.0, vec![send_hex("{rx[2]}"), wait(text("z"), 0.0)]),
                send_hex("{rx[0]}"),
                send_hex("{rx[1]}"),
            ],
        ),
    ]));
    assert_eq!(heads(&p), ["0/0/hex", "0/3/hex", "1/2/hex"], "{p:#?}");
}

#[test]
fn a_bad_trigger_is_the_only_problem() {
    let p = problems(&file(vec![rule(trig(TriggerKind::Hex, "AA 5G"), vec![send_hex("{rx[0]} {rx[7]}")])]));
    assert_eq!(heads(&p), ["0/-/trigger"], "{p:#?}");
}

#[test]
fn only_enabled_rules_block_and_generate_refuses_problems() {
    let mut f = file(vec![Rule { enabled: false, ..rule(t(""), vec![]) }, rule(t("A"), vec![])]);
    generate(&f, "x").expect("fine: the bad rule is off");
    f.rules[0].enabled = true;
    let e = generate(&f, "x").unwrap_err().english();
    assert!(e.starts_with("Rule #1: Enter the text"), "{e}");
}

#[test]
fn file_round_trip() {
    let f = file(vec![rule(
        t("A"),
        vec![
            new_action(ActionType::SendText),
            new_action(ActionType::SendHex),
            new_action(ActionType::Sleep),
            Action::Repeat { count: Some(10.0), actions: vec![new_action(ActionType::Log)] },
            new_action(ActionType::RepeatUntil),
            new_action(ActionType::WaitFor),
            new_action(ActionType::Stop),
        ],
    )]);
    let s = serialize_sim_file(&f);
    assert_eq!(parse_sim_file(&s).unwrap(), f);
    assert_eq!(serialize_sim_file(&parse_sim_file(&s).unwrap()), s);
    assert!(
        s.ends_with("}\n")
            && s.contains("\"ifRunning\": \"ignore\"")
            && s.contains(
                "\"ms\": 100
"
            ),
        "{s}"
    );
    for bad in ["{", "[]", r#"{"version":2,"rules":[]}"#, r#"{"version":1,"rules":[{"actions":[{"type":"jump"}]}]}"#] {
        assert!(parse_sim_file(bad).is_err(), "{bad}");
    }
    assert_eq!(
        parse_sim_file(r#"{"version":1,"rules":[{"actions":[{"type":"jump"}]}]}"#).unwrap_err().english(),
        "Action #1.1: unknown type \"jump\""
    );
    assert_eq!(parse_sim_file("[]").unwrap_err().english(), "Not a simulator file: no \"rules\" list");
    assert_eq!(
        parse_sim_file(r#"{"rules":[]}"#).unwrap_err().english(),
        "Simulator file version undefined is not supported (this TermWorker reads version 1)"
    );
}

#[test]
fn lenient_file_reading() {
    let f = parse_sim_file(
        r#"{"version":1,"log":false,"rules":[{"enabled":false,"trigger":{"kind":"start","value":"x"},"ifRunning":"queue",
        "actions":[{"type":"sleep"},{"type":"repeat","actions":[{"type":"stop"}]},{"type":"waitFor"},{"type":"repeatUntil","max":null}]},
        5,{"trigger":{"kind":"nope","value":3}}]}"#,
    )
    .unwrap();
    assert!(!f.log && f.rules.len() == 3 && !f.rules[0].enabled);
    assert_eq!(f.rules[0].trigger, start());
    assert_eq!(f.rules[0].if_running, IfRunning::Queue);
    assert_eq!(f.rules[0].actions[0], sleep(Some(0.0)));
    assert_eq!(f.rules[0].actions[1], repeat(1.0, vec![Action::Stop]));
    assert_eq!(f.rules[0].actions[2], wait(text(""), 1000.0));
    assert_eq!(f.rules[0].actions[3], until(Until::Received, text(""), None));
    assert_eq!(f.rules[1], new_rule());
    assert_eq!(f.rules[2], new_rule());
}

#[test]
fn summary_line() {
    assert_eq!(
        summary(&[
            send_text("OK\\r\\n"),
            repeat(3.0, vec![send_hex("01 {i}"), sleep(Some(10.0))]),
            wait(hexp("aa"), 500.0),
        ]),
        "Send \"OK\\r\\n\" · Repeat 3× [Send 01 {i} · Sleep 10 ms] · Wait for AA (500 ms)"
    );
    assert_eq!(summary(&[]), "Nothing");
    assert_eq!(count_actions(&[repeat(1.0, vec![Action::Stop, Action::Stop]), Action::Stop]), 4);
}

#[test]
fn generated_code_literals_and_escapes() {
    let code = generate(
        &file(vec![
            rule(t(r#"say "\\hi"\t"#), vec![send_text("{rx[0]}\\x80\\n")]),
            rule(trig(TriggerKind::Char, "ACK"), vec![send_hex("15")]),
            rule(trig(TriggerKind::Char, "é"), vec![Action::Log { text: "n={rx[-1]} all={rx}".into() }]),
            rule(t(r#"\\u0041\\x00\x7F\0"#), vec![send_text("\\\\u00ff")]),
        ]),
        "Simulator: test\nnext line",
    )
    .unwrap();
    let want = [
        "// Simulator: test next line",
        r#"sim.on("say \"\\hi\"\t", async (m) => {"#,
        r#"  m.send(sim.cat(sim.at(rx, 0), 0x80, "\n"));"#,
        "sim.on(0x06 /* ACK */, async (m) => {",
        "  m.send([0x15]);",
        r#"sim.on("é", async (m) => {"#,
        r#"  m.log("n=" + hex([sim.at(rx, -1)]) + " all=" + hex(rx));"#,
        // a typed backslash stays a backslash; control characters show as \xNN
        r#"sim.on("\\u0041\\x00\x7F\x00", async (m) => {"#,
        r#"  m.send("\\u00ff");"#,
    ];
    let lines: Vec<&str> = code.split('\n').collect();
    for line in want {
        assert!(lines.contains(&line), "missing line {line}\n{code}");
    }
}

#[test]
fn control_char_name_and_hex_patterns() {
    let code = generate(
        &file(vec![
            rule(trig(TriggerKind::Char, "xon"), vec![]),
            rule(trig(TriggerKind::Hex, "aa 0x55 ??"), vec![]),
            rule(trig(TriggerKind::Byte, " 0X5 "), vec![]),
            rule(t("A\\x80"), vec![]),
        ]),
        "n",
    )
    .unwrap();
    for line in [
        "sim.on(0x11 /* DC1 */, async (m) => {",
        "sim.on(sim.hex(\"AA 55 ??\"), async (m) => {",
        "sim.on(0x05, async (m) => {",
    ] {
        assert!(code.lines().any(|l| l.starts_with(line)), "missing {line}\n{code}");
    }
    assert!(code.contains("sim.on([0x41, 0x80], "), "{code}");
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("sim_fixtures")
}

/// Every fixture: generate and compare with the `.js` the TS made.
#[test]
fn fixtures_match_the_ts_generator() {
    let mut names: Vec<String> = fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".twsim"))
        .collect();
    names.sort();
    assert!(names.len() >= 3, "{names:?}");
    for name in names {
        let f = parse_sim_file(&fs::read_to_string(fixtures().join(&name)).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let code = generate(&f, &format!("Simulator: {name}")).unwrap_or_else(|e| panic!("{name}: {e}"));
        let want = fs::read_to_string(fixtures().join(name.replace(".twsim", ".js"))).unwrap().replace("\r\n", "\n");
        assert_eq!(code, want, "fixture {name}");
        // the fixture files are also stable through our serializer
        let again = parse_sim_file(&serialize_sim_file(&f)).unwrap();
        assert_eq!(again, f, "{name} round trip");
    }
}
