//! `settings.json` (parity E2), the simulator store and the adapter list.

use std::fs;
use std::path::PathBuf;

use serde_json::json;
use tw_model::netcfg::*;
use tw_model::settings::{self, Fcs, HdlcFormat, Settings};
use tw_model::sim::*;
use tw_model::simstore::*;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tw-model-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

#[test]
fn defaults_when_missing() {
    let dir = tmp("missing");
    let l = settings::load(&dir);
    assert!(l.note.is_none());
    let s = l.settings;
    assert_eq!(s, Settings::default());
    assert_eq!((s.tftp.port, s.tftp.allow_upload, s.tftp.folder.as_str()), (69, false, ""));
    assert_eq!(
        (s.hdlc.chunk, s.hdlc.gap_ms, s.hdlc.format, s.hdlc.config.fcs, s.hdlc.config.max_frame),
        (256, 0, HdlcFormat::Hex, Fcs::Fcs16, 4096)
    );
    assert_eq!(s.panel_height("simulator", 260.0), 260.0);
    assert!(s.download_dir.is_none());
}

#[test]
fn save_and_load_round_trip() {
    let dir = tmp("roundtrip");
    let mut s = Settings::default();
    s.tftp.folder = "/srv/tftp".into();
    s.tftp.port = 6969;
    s.tftp.allow_upload = true;
    s.hdlc.config.fcs = Fcs::Fcs32;
    s.hdlc.format = HdlcFormat::Text;
    s.hdlc.chunk = 128;
    s.download_dir = Some("/dl".into());
    s.remember_script("/a.js");
    s.remember_sim("/b.twsim");
    s.set_panel_height("simulator", Some(301.6));
    s.netcfg.applied.push(Applied {
        id: "eth0".into(),
        name: "Ethernet".into(),
        ip: "192.168.1.100".into(),
        prefix: 24,
        before: Saved {
            method: "dhcp".into(),
            addresses: vec![],
            gateway: None,
            connection: Some("Wired".into()),
            never_default: Some(false),
            ignore_auto_dns: None,
            metric: Some("auto".into()),
        },
    });
    settings::save(&dir, &s).unwrap();
    assert!(!dir.join("settings.json.tmp").exists());
    let l = settings::load(&dir);
    assert!(l.note.is_none());
    assert_eq!(l.settings, s);
    assert_eq!(l.settings.panel_height("simulator", 1.0), 302.0);
    // camelCase keys of the localStorage objects
    let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(raw["tftp"]["allowUpload"], json!(true));
    assert_eq!(raw["hdlc"]["config"]["escapeControlChars"], json!(false));
    assert_eq!(raw["netcfg"]["applied"][0]["before"]["neverDefault"], json!(false));
    assert_eq!(raw["panelHeight"]["simulator"], json!(302.0));
    s.set_panel_height("simulator", None);
    assert_eq!(s.panel_height("simulator", 260.0), 260.0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_file_is_backed_up() {
    let dir = tmp("corrupt");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("settings.json"), "{ not json").unwrap();
    let l = settings::load(&dir);
    assert_eq!(l.settings, Settings::default());
    assert!(l.note.unwrap().english().contains("settings.json.bak"));
    assert_eq!(fs::read_to_string(dir.join("settings.json.bak")).unwrap(), "{ not json");
    // valid JSON that is not an object is corrupt too
    fs::write(dir.join("settings.json"), "[1]").unwrap();
    assert!(settings::load(&dir).note.is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lenient_sections() {
    let dir = tmp("lenient");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("settings.json"),
        json!({
            "tftp": { "folder": 5, "port": 70000, "allowUpload": "yes" },
            "hdlc": { "chunk": 0, "gapMs": 5, "format": "bin" },
            "recentScripts": ["a", 1, "b", "c", "d", "e", "f", "g", "h", "i"],
            "recentSims": "nope",
            "downloadDir": 3,
            "panelHeight": { "a": 120, "b": -4, "c": "x" },
            "netcfg": { "applied": [{ "id": "x", "name": "n", "ip": "1.2.3.4", "prefix": 24 },
                                    { "id": "y", "name": "n", "ip": "1.2.3.4", "prefix": 24,
                                      "before": { "method": "dhcp", "addresses": [], "gateway": null, "connection": null } }] },
            "unknownKey": true
        })
        .to_string(),
    )
    .unwrap();
    let l = settings::load(&dir);
    assert!(l.note.is_none());
    let s = l.settings;
    assert_eq!((s.tftp.folder.as_str(), s.tftp.port, s.tftp.allow_upload), ("", 69, false));
    assert_eq!(s.hdlc, Settings::default().hdlc);
    assert_eq!(s.recent_scripts, ["a", "b", "c", "d", "e", "f", "g", "h"]);
    assert!(s.recent_sims.is_empty() && s.download_dir.is_none());
    assert_eq!(s.panel_height.len(), 1);
    assert_eq!(s.netcfg.applied.len(), 1);
    assert_eq!(s.netcfg.applied[0].id, "y");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn recent_lists_dedupe_and_cap() {
    let mut s = Settings::default();
    for i in 0..10 {
        s.remember_sim(&format!("/f{i}.twsim"));
    }
    s.remember_sim("/f5.twsim");
    assert_eq!(s.recent_sims.len(), 8);
    assert_eq!(s.recent_sims[0], "/f5.twsim");
    assert_eq!(s.recent_sims[1], "/f9.twsim");
    assert_eq!(s.recent_sims.iter().filter(|p| *p == "/f5.twsim").count(), 1);
    assert!(!s.recent_sims.contains(&"/f0.twsim".to_string()));
    s.forget_sim("/f9.twsim");
    assert_eq!(s.recent_sims[1], "/f8.twsim");
    s.remember_script("/s.js");
    s.forget_script("/s.js");
    assert!(s.recent_scripts.is_empty());
}

fn adapter(id: &str, method: &str) -> Adapter {
    Adapter {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        method: method.into(),
        dhcp: None,
        connected: true,
        addresses: vec![],
        gateways: vec![],
        wireless: false,
    }
}

fn saved(method: &str) -> Saved {
    Saved {
        method: method.into(),
        addresses: vec![],
        gateway: None,
        connection: None,
        never_default: None,
        ignore_auto_dns: None,
        metric: None,
    }
}

#[test]
fn applied_list_logic() {
    let mut list = Vec::new();
    record_applied(&mut list, "eth0", "Ethernet", "10.0.0.100", 24, saved("dhcp"));
    // a second apply keeps the first "before"
    record_applied(&mut list, "eth0", "Ethernet", "10.0.0.101", 24, saved("manual"));
    record_applied(&mut list, "eth1", "Other", "10.1.0.100", 16, saved("link-local"));
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].ip, "10.0.0.101");
    assert_eq!(list[0].before.method, "dhcp");
    // prune: eth0 went back to DHCP outside TermWorker, eth1 is still static, eth9 is unknown
    record_applied(&mut list, "eth9", "Gone", "10.9.0.100", 24, saved("dhcp"));
    let adapters = [adapter("eth0", "dhcp"), adapter("eth1", "manual")];
    assert!(prune_applied(&mut list, &adapters));
    assert_eq!(list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["eth1", "eth9"]);
    assert!(!prune_applied(&mut list, &adapters));
    forget_applied(&mut list, "eth1");
    assert_eq!(list.len(), 1);
}

#[test]
fn netcfg_helpers() {
    assert_eq!(suggest_for("192.168.1.1").as_deref(), Some("192.168.1.100"));
    assert_eq!(suggest_for(" 10.0.0.100 ").as_deref(), Some("10.0.0.101"));
    assert_eq!(suggest_for("192.168.1.256"), None);
    assert_eq!(suggest_for("192.168.1"), None);
    assert_eq!(suggest_for("a.b.c.d"), None);
    assert_eq!(method_label("dhcp"), "DHCP");
    assert_eq!(method_label("weird"), "weird");
    let mut s = saved("manual");
    assert_eq!(describe_saved(&s), "static (no address)");
    s.addresses = vec!["192.168.1.10/24".into(), "10.0.0.2/8".into()];
    assert_eq!(describe_saved(&s), "static 192.168.1.10/24, 10.0.0.2/8");
    assert_eq!(describe_saved(&saved("link-local")), "Link-local");
}

// ------------------------------------------------------------------ simstore

fn rules(text: &str) -> SimFile {
    let mut f = new_file();
    let mut r = new_rule();
    r.trigger.value = "AT".into();
    r.actions = vec![Action::SendText { text: text.into() }];
    f.rules.push(r);
    f
}

#[test]
fn simstore_dirty_save_open_close() {
    let dir = tmp("simstore");
    fs::create_dir_all(&dir).unwrap();
    let mut st = SimStore::new(vec![]);
    assert_eq!(st.get("t1").title(), "Untitled");
    assert!(!st.get("t1").dirty());
    assert!(st.can_close_tab("t1").is_none() && st.can_close_tab("none").is_none() && st.can_close_window().is_empty());

    st.get("t1").file = rules("OK\\r\\n");
    assert!(st.get("t1").dirty());
    let q = st.can_close_tab("t1").unwrap();
    assert_eq!(q, "The simulator rules \"Untitled\" have unsaved changes. Close the tab anyway and lose them?");
    st.get("t2");
    st.get("t3").file = rules("x");
    assert_eq!(st.can_close_window().iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["t1", "t3"]);
    assert!(st.can_close_window()[0].1.contains("Close the window anyway"));

    // save as: asks for a path, adds .twsim
    assert_eq!(st.save_step("t1", false), SaveStep::AskPath { default_path: "simulator.twsim".into() });
    let target = dir.join("modem").to_string_lossy().into_owned();
    st.save_file("t1", &target).unwrap();
    let saved_path = format!("{target}.twsim");
    assert_eq!(st.peek("t1").unwrap().path.as_deref(), Some(saved_path.as_str()));
    assert!(!st.peek("t1").unwrap().dirty());
    assert_eq!(st.peek("t1").unwrap().title(), "modem.twsim");
    assert_eq!(st.recent, std::slice::from_ref(&saved_path));
    assert_eq!(st.save_step("t1", false), SaveStep::Write(saved_path.clone()));
    assert_eq!(st.save_step("t1", true), SaveStep::AskPath { default_path: saved_path.clone() });

    // open it in another tab
    st.open_file("t2", &saved_path).unwrap();
    assert_eq!(st.peek("t2").unwrap().file, rules("OK\\r\\n"));
    assert_eq!(st.peek("t2").unwrap().selected, Some(0));
    assert!(st.peek("t2").unwrap().discard_question("Open").is_none());

    // errors: wrong extension, missing file (forgotten from the recent list), bad content
    assert!(st
        .open_file("t2", &dir.join("x.txt").to_string_lossy())
        .unwrap_err()
        .english()
        .contains("Not a simulator file"));
    let missing = dir.join("gone.twsim").to_string_lossy().into_owned();
    st.recent.push(missing.clone());
    assert!(st.open_file("t2", &missing).unwrap_err().english().contains("Cannot read"));
    assert!(!st.recent.contains(&missing));
    let bad = dir.join("bad.twsim");
    fs::write(&bad, "{").unwrap();
    assert!(st.open_file("t2", &bad.to_string_lossy()).unwrap_err().english().contains("Not a simulator file (JSON)"));

    // export
    let plan = st.export_plan("t1").unwrap();
    assert_eq!(plan.default_path, format!("{target}.js"));
    assert!(plan.code.contains("// Simulator: modem.twsim") && plan.code.contains("m.send(\"OK\\r\\n\");"));
    let out = dir.join("export").to_string_lossy().into_owned();
    SimStore::export_write(&out, &plan.code).unwrap();
    assert_eq!(fs::read_to_string(format!("{out}.js")).unwrap(), plan.code);
    st.get("t4").file = rules("{i}");
    assert!(st
        .export_plan("t4")
        .unwrap_err()
        .english()
        .starts_with("Fix the rules first.\n\nRule #1: {i} is the repeat number"));

    // new file, tab closed
    st.new_file("t1");
    assert!(st.peek("t1").unwrap().path.is_none() && !st.peek("t1").unwrap().dirty());
    assert_eq!(st.tab_closed("t1"), None);
    assert!(st.peek("t1").is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn simstore_run_state() {
    let mut st = SimStore::new(vec!["/a.twsim".into()]);
    st.get("t").file = rules("x");
    assert_eq!(st.get("t").cannot_start(true), None);
    assert_eq!(st.get("t").cannot_start(false).map(|m| m.english()).as_deref(), Some("The tab is not connected"));
    let plan = st.prepare_start("t", true).unwrap();
    assert_eq!(plan.name, "Simulator: Untitled");
    assert!(plan.code.contains("sim.on(\"AT\""));
    assert!(plan.dir.is_none());
    assert!(!st.peek("t").unwrap().stale());
    st.started("t", Some(7), true);
    assert_eq!(st.stop_target("t"), Some(7));
    assert!(st.sim_notify(7, &[(1, 3), (2, 0)]));
    assert_eq!(st.peek("t").unwrap().hits.get(&1), Some(&3));
    assert!(!st.sim_notify(99, &[]));
    // edits since Start make the run stale
    st.get("t").file.rules[0].enabled = false;
    st.get("t").file.rules[0].enabled = true;
    assert!(!st.peek("t").unwrap().stale());
    st.get("t").file.log = false;
    assert!(st.peek("t").unwrap().stale());
    assert!(st.run_state(7, false));
    assert!(!st.run_state(7, false));
    assert_eq!(st.stop_target("t"), None);
    // problems block Start
    st.get("t").file.rules[0].trigger.value.clear();
    assert_eq!(
        st.prepare_start("t", true).unwrap_err().english(),
        "A rule has a problem: fix the fields marked in red"
    );
    st.get("t").file.rules.clear();
    assert_eq!(st.prepare_start("t", true).unwrap_err().english(), "Add a rule first");
    st.started("t", Some(8), true);
    assert_eq!(st.tab_closed("t"), Some(8));
    // helpers
    assert_eq!(base_name("C:\\x\\m.twsim"), "m.twsim");
    assert_eq!(dir_name("/a/b/m.twsim"), Some("/a/b"));
    assert_eq!(dir_name("m.twsim"), None);
    assert_eq!(st.recent, ["/a.twsim"]);
}
