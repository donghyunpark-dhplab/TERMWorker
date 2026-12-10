//! Quick connect (parity row 2), validation, names and the `sessions.json` file.

use serde_json::{json, Value};
use tw_model::profiles::*;

fn vc(c: &Connection) -> Option<String> {
    validate_connection(c).map(|m| m.english())
}

fn serial(c: &Connection) -> &SerialConnection {
    match c {
        Connection::Serial(s) => s,
        other => panic!("not serial: {other:?}"),
    }
}

#[test]
fn quick_connect_examples() {
    let c = parse_quick_connect("COM3 115200").unwrap();
    assert_eq!((serial(&c).port.as_str(), serial(&c).baud_rate), ("COM3", 115200));
    let c = parse_quick_connect("com4 9600").unwrap();
    assert_eq!((serial(&c).port.as_str(), serial(&c).baud_rate), ("COM4", 9600));
    let c = parse_quick_connect("/dev/ttyUSB0").unwrap();
    assert_eq!((serial(&c).port.as_str(), serial(&c).baud_rate), ("/dev/ttyUSB0", 115200));
    assert!(serial(&c).auto_reconnect && serial(&c).dtr && serial(&c).rts);

    let Connection::Ssh(s) = parse_quick_connect("root@h").unwrap() else { panic!() };
    assert_eq!((s.host.as_str(), s.username.as_str(), s.port, s.auth), ("h", "root", 22, SshAuth::Password));
    let Connection::Ssh(s) = parse_quick_connect("user@host:2222").unwrap() else { panic!() };
    assert_eq!((s.host.as_str(), s.port), ("host", 2222));
    let Connection::Ssh(s) = parse_quick_connect("ssh myhost").unwrap() else { panic!() };
    assert_eq!((s.host.as_str(), s.username.as_str()), ("myhost", ""));
    let Connection::Ssh(s) = parse_quick_connect("myhost").unwrap() else { panic!() };
    assert_eq!(s.host, "myhost");

    let Connection::Telnet(t) = parse_quick_connect("telnet h:2323").unwrap() else { panic!() };
    assert_eq!((t.host.as_str(), t.port), ("h", 2323));
    let Connection::Telnet(t) = parse_quick_connect("TELNET h").unwrap() else { panic!() };
    assert_eq!(t.port, 23);
    let Connection::Raw(t) = parse_quick_connect("raw h:5000").unwrap() else { panic!() };
    assert_eq!((t.host.as_str(), t.port), ("h", 5000));
    let Connection::Raw(t) = parse_quick_connect("h:5000").unwrap() else { panic!() };
    assert_eq!((t.host.as_str(), t.port), ("h", 5000));
    let Connection::Raw(t) = parse_quick_connect("[fe80::1]:9000").unwrap() else { panic!() };
    assert_eq!((t.host.as_str(), t.port), ("fe80::1", 9000));
    let Connection::Ssh(s) = parse_quick_connect("me@[::1]").unwrap() else { panic!() };
    assert_eq!((s.host.as_str(), s.username.as_str()), ("::1", "me"));
}

#[test]
fn the_serial_examples_of_the_sidebar_hint_are_accepted() {
    let c = parse_quick_connect("/dev/ttyUSB0 115200").unwrap();
    assert_eq!((serial(&c).port.as_str(), serial(&c).baud_rate), ("/dev/ttyUSB0", 115200));
    let c = parse_quick_connect("COM3 115200").unwrap();
    assert_eq!((serial(&c).port.as_str(), serial(&c).baud_rate), ("COM3", 115200));
}

#[test]
fn quick_connect_rejects_and_edge_cases() {
    for bad in ["", "   ", "a:b", "host:", ":22", "@h", "a@", "ssh"] {
        // "ssh" alone and "@h"/"a@" are hosts to the regex; only truly unparsable ones are None
        let r = parse_quick_connect(bad);
        match bad {
            "" | "   " | "a:b" | "host:" | ":22" => assert!(r.is_none(), "{bad:?} -> {r:?}"),
            _ => assert!(r.is_some(), "{bad:?}"),
        }
    }
    let Connection::Ssh(s) = parse_quick_connect("@h").unwrap() else { panic!() };
    assert_eq!((s.host.as_str(), s.username.as_str()), ("@h", ""));
    // `ssh` with no second word is the host "ssh"
    let Connection::Ssh(s) = parse_quick_connect("ssh").unwrap() else { panic!() };
    assert_eq!(s.host, "ssh");
    // `COM` with no digits is not a serial port
    assert!(matches!(parse_quick_connect("COM").unwrap(), Connection::Ssh(_)));
    // a baud word that is not digits is ignored
    assert_eq!(serial(&parse_quick_connect("COM1 fast").unwrap()).baud_rate, 115200);
}

#[test]
fn names_descriptions_validation() {
    let c = parse_quick_connect("COM3 9600").unwrap();
    assert_eq!(describe_connection(&c), "COM3 · 9600 8N1");
    assert_eq!(auto_name(&c), "COM3");
    assert_eq!(vc(&c), None);
    let empty = default_connection(ConnectionKind::Serial, "");
    assert_eq!(describe_connection(&empty), "? · 115200 8N1");
    assert_eq!(auto_name(&empty), "Serial");
    assert_eq!(vc(&empty).as_deref(), Some("Select a serial port."));

    let ssh = parse_quick_connect("root@h:2200").unwrap();
    assert_eq!(describe_connection(&ssh), "root@h:2200");
    assert_eq!(auto_name(&ssh), "root@h");
    assert_eq!(vc(&ssh), None);
    let mut blank = default_connection(ConnectionKind::Ssh, "");
    assert_eq!(auto_name(&blank), "SSH");
    assert_eq!(vc(&blank).as_deref(), Some("Enter a host name or IP address."));
    if let Connection::Ssh(s) = &mut blank {
        s.host = "h".into();
        assert_eq!(vc(&Connection::Ssh(s.clone())).as_deref(), Some("Enter a user name."));
        s.username = "u".into();
        s.auth = SshAuth::PublicKey;
        s.key_path = Some("  ".into());
        assert_eq!(vc(&Connection::Ssh(s.clone())).as_deref(), Some("Choose a private key file."));
        s.key_path = Some("k".into());
        s.port = 0;
        assert_eq!(vc(&Connection::Ssh(s.clone())).as_deref(), Some("Port must be between 1 and 65535."));
    }
    let raw = parse_quick_connect("raw h:5000").unwrap();
    assert_eq!(describe_connection(&raw), "h:5000");
    assert_eq!(auto_name(&default_connection(ConnectionKind::Raw, "")), "Raw TCP");
    assert_eq!(auto_name(&default_connection(ConnectionKind::Telnet, "")), "Telnet");
    assert_eq!(
        vc(&default_connection(ConnectionKind::Telnet, "")).as_deref(),
        Some("Enter a host name or IP address.")
    );
}

#[test]
fn tables() {
    assert_eq!(BAUD_RATES.len(), 17);
    assert_eq!(ENCODINGS.len(), 7);
    assert_eq!(encoding_label("euc-kr"), "Korean");
    assert_eq!(encoding_label("utf-8"), "UTF-8");
    assert_eq!(encoding_label("koi8-r"), "KOI8-R");
    let id = new_id();
    assert_eq!(id.len(), 36);
    assert_eq!(id.as_bytes()[14], b'4');
    assert_ne!(id, new_id());
    let p = profile_from_connection("x".into(), parse_quick_connect("root@h").unwrap(), Some("  "));
    assert_eq!(p.name, "root@h");
    assert_eq!(p.options, TerminalOptions::default());
}

/// A file as 0.3.x wrote it, with a field this version does not know.
fn sample() -> Value {
    json!({
        "version": 1,
        "sessions": [
            { "id": "a", "name": "Router", "connection": { "kind": "serial", "port": "COM3", "baudRate": 115200, "dataBits": 8,
              "parity": "none", "stopBits": 1, "flowControl": "none", "autoReconnect": true, "dtr": true, "rts": false },
              "options": { "encoding": "euc-kr", "enterSends": "crlf", "localEcho": true, "implicitCr": false } },
            { "id": "b", "name": "Lab", "connection": { "kind": "ssh", "host": "h", "port": 2222, "username": "root",
              "auth": "publicKey", "keyPath": "/k/id", "keepaliveSecs": 30, "future": [1, 2] },
              "options": { "encoding": "utf-8", "enterSends": "cr", "localEcho": false, "implicitCr": true, "newOpt": "x" }, "tag": "t" },
            { "id": "c", "name": "T", "connection": { "kind": "telnet", "host": "h", "port": 23 },
              "options": { "encoding": "utf-8", "enterSends": "lf", "localEcho": false, "implicitCr": false } },
            { "id": "d", "name": "R", "connection": { "kind": "raw", "host": "h", "port": 5000 },
              "options": { "encoding": "utf-8", "enterSends": "cr", "localEcho": false, "implicitCr": false } }
        ]
    })
}

#[test]
fn sessions_json_round_trip() {
    let dir = std::env::temp_dir().join(format!("tw-model-sessions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let empty = load_sessions(&dir).unwrap();
    assert_eq!(serde_json::to_value(&empty).unwrap(), json!({ "version": 1, "sessions": [] }));

    let file: SessionsFile = serde_json::from_value(sample()).unwrap();
    assert_eq!(file.sessions.len(), 4);
    assert_eq!(file.sessions[1].connection.kind(), ConnectionKind::Ssh);
    save_sessions(&dir, &file).unwrap();
    assert!(!sessions_path(&dir).with_extension("json.tmp").exists());
    let back = load_sessions(&dir).unwrap();
    assert_eq!(back, file);
    // same JSON value, unknown fields included
    assert_eq!(serde_json::to_value(&back).unwrap(), sample());

    std::fs::write(sessions_path(&dir), "{ nope").unwrap();
    assert!(load_sessions(&dir).unwrap_err().english().contains("corrupt"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_profiles_get_defaults() {
    let f: SessionsFile = serde_json::from_value(json!({
        "version": 1,
        "sessions": [{ "id": "a", "name": "n", "connection": { "kind": "ssh", "host": "h", "username": "u" } }]
    }))
    .unwrap();
    let Connection::Ssh(s) = &f.sessions[0].connection else { panic!() };
    assert_eq!((s.port, s.keepalive_secs, s.auth), (22, 30, SshAuth::Password));
    assert_eq!(f.sessions[0].options, TerminalOptions::default());
}

/// A 0.4.0 file: the SSH connection also has `legacyAlgorithms` and `upload`. The 0.3.2 reader keeps
/// unknown fields, so what matters is that every 0.3.2 field is where it was and the new keys are
/// added inside the ssh connection object only.
#[test]
fn sessions_json_with_upload_settings_keeps_the_032_shape() {
    let mut new = sample();
    let ssh = new["sessions"][1]["connection"].as_object_mut().unwrap();
    ssh.insert("legacyAlgorithms".into(), json!(true));
    ssh.insert(
        "upload".into(),
        json!({
            "files": ["out/fw-*.bin"],
            "remoteDir": "/tmp/up",
            "before": [{ "enabled": true, "command": "mkdir -p /tmp/up", "continueOnFail": false }],
            "after": [{ "enabled": false, "command": "chmod +x {file}", "continueOnFail": true }]
        }),
    );
    let file: SessionsFile = serde_json::from_value(new.clone()).unwrap();
    let Connection::Ssh(s) = &file.sessions[1].connection else { panic!() };
    assert!(s.legacy_algorithms);
    assert_eq!(s.upload.files, ["out/fw-*.bin"]);
    assert_eq!(s.upload.remote_dir, "/tmp/up");
    assert!(!s.upload.after[0].enabled && s.upload.after[0].continue_on_fail);
    // Unknown fields (from a later version) still survive next to the new ones.
    assert_eq!(s.extra["future"], json!([1, 2]));

    let back = serde_json::to_value(&file).unwrap();
    assert_eq!(back, new, "a save must not change or drop anything");

    // Against the 0.3.2 file: the same top level and sessions, and only the ssh connection grew.
    let old = sample();
    assert_eq!(back["version"], old["version"]);
    let keys = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    for (i, (n, o)) in back["sessions"].as_array().unwrap().iter().zip(old["sessions"].as_array().unwrap()).enumerate()
    {
        assert_eq!(keys(n), keys(o), "session {i}: top-level keys");
        assert_eq!(n["options"], o["options"], "session {i}: options");
        let (nc, oc) = (n["connection"].as_object().unwrap(), o["connection"].as_object().unwrap());
        for (k, v) in oc {
            assert_eq!(nc.get(k), Some(v), "session {i}: connection.{k}");
        }
        let added: Vec<&String> = nc.keys().filter(|k| !oc.contains_key(*k)).collect();
        if i == 1 {
            assert_eq!(added.len(), 2, "{added:?}");
        } else {
            assert!(added.is_empty(), "session {i} gained {added:?}");
        }
    }

    // An SSH session with nothing set up writes neither key (the file stays what 0.3.2 wrote).
    let plain: SessionsFile = serde_json::from_value(sample()).unwrap();
    let Connection::Ssh(p) = &plain.sessions[1].connection else { panic!() };
    assert!(!p.legacy_algorithms && p.upload.is_empty());
}
