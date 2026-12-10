//! What a script's `sessions.open(target)` means (0.3.2 `resolveTarget` of `src/lib/script.ts`): a saved
//! session's name, quick-connect text, or an object like `{ type: "ssh", host, user, password }`.
//!
//! The errors are English on purpose: they go back to the script as its exception text (SCRIPTING.md).

use serde_json::Value;
use tw_model::profiles::{
    default_connection, new_id, parse_quick_connect, profile_from_connection, validate_connection, Connection,
    ConnectionKind, EnterSends, FlowControl, Parity, Profile,
};

/// The session to open, and the password or key passphrase the script gave (kept in memory only).
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub profile: Profile,
    pub secret: Option<String>,
}

fn checked(profile: Profile, secret: Option<String>) -> Result<Resolved, String> {
    match validate_connection(&profile.connection) {
        Some(err) => Err(format!("sessions.open: {err}")),
        None => Ok(Resolved { profile, secret }),
    }
}

fn kind_of(name: &str) -> Option<ConnectionKind> {
    Some(match name {
        "serial" => ConnectionKind::Serial,
        "ssh" => ConnectionKind::Ssh,
        "telnet" => ConnectionKind::Telnet,
        "raw" => ConnectionKind::Raw,
        _ => return None,
    })
}

/// JavaScript's `String(v)` for the values a script passes.
fn string_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

/// JavaScript's `Number(v)`; `None` when it is not a number (NaN).
fn number_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// A port number; 0 (which the checks refuse) when it is not one that fits.
fn port_of(v: &Value) -> u16 {
    number_of(v).filter(|n| (0.0..=65535.0).contains(n)).map_or(0, |n| n as u16)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// The first of `keys` that is set (not null).
fn first<'a>(o: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| o.get(*k).filter(|v| !v.is_null()))
}

pub fn resolve_target(target: &Value, profiles: &[Profile]) -> Result<Resolved, String> {
    if let Value::String(text) = target {
        let name = text.trim();
        let saved = profiles
            .iter()
            .find(|p| p.name == name)
            .or_else(|| profiles.iter().find(|p| p.name.to_lowercase() == name.to_lowercase()));
        if let Some(saved) = saved {
            return Ok(Resolved { profile: saved.clone(), secret: None });
        }
        let c = parse_quick_connect(name)
            .ok_or_else(|| format!("No saved session is named \"{name}\", and it is not a quick-connect address"))?;
        return checked(profile_from_connection(new_id(), c, None), None);
    }
    let Value::Object(o) = target else {
        return Err("sessions.open: give a saved session name, quick-connect text or an object".into());
    };
    let kind = first(o, &["type", "kind"]).map(string_of).unwrap_or_default();
    let Some(kind) = kind_of(&kind) else {
        return Err("sessions.open: type is \"serial\", \"ssh\", \"telnet\" or \"raw\"".into());
    };
    let mut conn = default_connection(kind, "");
    match &mut conn {
        Connection::Serial(c) => {
            c.port = o.get("port").map(string_of).unwrap_or_default();
            if let Some(b) = first(o, &["baud", "baudRate"]).and_then(number_of) {
                c.baud_rate = b as u32;
            }
            if let Some(v) = o.get("dataBits").filter(|v| !v.is_null()).and_then(number_of) {
                c.data_bits = v as u8;
            }
            if let Some(v) = o.get("parity").filter(|v| !v.is_null()) {
                c.parity = serde_json::from_value::<Parity>(Value::String(string_of(v))).unwrap_or(c.parity);
            }
            if let Some(v) = o.get("stopBits").filter(|v| !v.is_null()).and_then(number_of) {
                c.stop_bits = v as u8;
            }
            if let Some(v) = o.get("flowControl").filter(|v| !v.is_null()) {
                c.flow_control =
                    serde_json::from_value::<FlowControl>(Value::String(string_of(v))).unwrap_or(c.flow_control);
            }
            if let Some(v) = o.get("dtr").filter(|v| !v.is_null()) {
                c.dtr = truthy(v);
            }
            if let Some(v) = o.get("rts").filter(|v| !v.is_null()) {
                c.rts = truthy(v);
            }
            if let Some(v) = o.get("autoReconnect").filter(|v| !v.is_null()) {
                c.auto_reconnect = truthy(v);
            }
        }
        Connection::Ssh(c) => {
            c.host = o.get("host").map(string_of).unwrap_or_default();
            if let Some(p) = o.get("port").filter(|v| !v.is_null()) {
                c.port = port_of(p);
            }
            c.username = first(o, &["user", "username"]).map(string_of).unwrap_or_default();
            if let Some(k) = o.get("keyPath").filter(|v| truthy(v)) {
                c.auth = tw_model::profiles::SshAuth::PublicKey;
                c.key_path = Some(string_of(k));
            }
        }
        Connection::Telnet(c) | Connection::Raw(c) => {
            c.host = o.get("host").map(string_of).unwrap_or_default();
            if let Some(p) = o.get("port").filter(|v| !v.is_null()) {
                c.port = port_of(p);
            }
        }
    }
    let name = o.get("name").filter(|v| !v.is_null()).map(string_of);
    let mut profile = profile_from_connection(new_id(), conn, name.as_deref());
    if let Some(e) = o.get("encoding").filter(|v| !v.is_null()) {
        profile.options.encoding = string_of(e);
    }
    if let Some(v) = o.get("enterSends").filter(|v| !v.is_null()) {
        profile.options.enter_sends =
            serde_json::from_value::<EnterSends>(Value::String(string_of(v))).unwrap_or(profile.options.enter_sends);
    }
    // Kept in memory only, like a password typed into the dialog.
    let secret = first(o, &["password", "passphrase"]).map(string_of);
    checked(profile, secret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn saved(name: &str, text: &str) -> Profile {
        profile_from_connection(new_id(), parse_quick_connect(text).unwrap(), Some(name))
    }

    #[test]
    fn a_saved_name_wins_over_quick_connect_and_ignores_case() {
        let profiles = [saved("Lab Router", "root@10.0.0.1"), saved("com3", "COM3 9600")];
        let r = resolve_target(&json!(" lab router "), &profiles).unwrap();
        assert_eq!(r.profile, profiles[0]);
        assert_eq!(r.secret, None);
        // The exact name is preferred to a case-insensitive one.
        let two = [saved("A", "raw h:1"), saved("a", "raw h:2")];
        assert_eq!(resolve_target(&json!("a"), &two).unwrap().profile, two[1]);
    }

    #[test]
    fn quick_connect_text_and_its_errors() {
        let r = resolve_target(&json!("telnet 10.0.0.5:2323"), &[]).unwrap();
        assert!(matches!(&r.profile.connection, Connection::Telnet(c) if c.host == "10.0.0.5" && c.port == 2323));
        assert_eq!(
            resolve_target(&json!("no:such"), &[]).unwrap_err(),
            "No saved session is named \"no:such\", and it is not a quick-connect address"
        );
        assert_eq!(
            resolve_target(&json!(5), &[]).unwrap_err(),
            "sessions.open: give a saved session name, quick-connect text or an object"
        );
        assert_eq!(
            resolve_target(&Value::Null, &[]).unwrap_err(),
            "sessions.open: give a saved session name, quick-connect text or an object"
        );
    }

    #[test]
    fn a_serial_object() {
        let r = resolve_target(
            &json!({"type":"serial","port":"COM7","baud":9600,"dataBits":7,"parity":"even","stopBits":2,
                    "flowControl":"hardware","dtr":false,"rts":0,"autoReconnect":false,
                    "encoding":"euc-kr","enterSends":"crlf","name":"Bench"}),
            &[],
        )
        .unwrap();
        let Connection::Serial(c) = &r.profile.connection else { panic!() };
        assert_eq!((c.port.as_str(), c.baud_rate, c.data_bits, c.stop_bits), ("COM7", 9600, 7, 2));
        assert_eq!((c.parity, c.flow_control), (Parity::Even, FlowControl::Hardware));
        assert!(!c.dtr && !c.rts && !c.auto_reconnect);
        assert_eq!(r.profile.name, "Bench");
        assert_eq!(r.profile.options.encoding, "euc-kr");
        assert_eq!(r.profile.options.enter_sends, EnterSends::Crlf);
        // `baudRate` is the long name of `baud`.
        let r = resolve_target(&json!({"kind":"serial","port":"COM1","baudRate":57600}), &[]).unwrap();
        assert!(matches!(&r.profile.connection, Connection::Serial(c) if c.baud_rate == 57600));
    }

    #[test]
    fn an_ssh_object_keeps_the_password_apart_from_the_profile() {
        let r = resolve_target(&json!({"type":"ssh","host":"10.0.0.2","user":"root","password":"pw"}), &[]).unwrap();
        assert_eq!(r.secret.as_deref(), Some("pw"));
        let Connection::Ssh(c) = &r.profile.connection else { panic!() };
        assert_eq!((c.host.as_str(), c.port, c.username.as_str()), ("10.0.0.2", 22, "root"));
        assert!(!serde_json::to_string(&r.profile).unwrap().contains("pw"));
        // A key file switches to key login; the passphrase is the secret.
        let r = resolve_target(
            &json!({"type":"ssh","host":"h","username":"u","keyPath":"/k/id","passphrase":"pp","port":2222}),
            &[],
        )
        .unwrap();
        let Connection::Ssh(c) = &r.profile.connection else { panic!() };
        assert_eq!(
            (c.auth, c.key_path.as_deref(), c.port),
            (tw_model::profiles::SshAuth::PublicKey, Some("/k/id"), 2222)
        );
        assert_eq!(r.secret.as_deref(), Some("pp"));
    }

    #[test]
    fn bad_objects_say_what_is_wrong() {
        assert_eq!(
            resolve_target(&json!({"type":"ftp"}), &[]).unwrap_err(),
            "sessions.open: type is \"serial\", \"ssh\", \"telnet\" or \"raw\""
        );
        assert_eq!(
            resolve_target(&json!({"host":"x"}), &[]).unwrap_err(),
            "sessions.open: type is \"serial\", \"ssh\", \"telnet\" or \"raw\""
        );
        assert_eq!(resolve_target(&json!({"type":"serial"}), &[]).unwrap_err(), "sessions.open: Select a serial port.");
        assert_eq!(
            resolve_target(&json!({"type":"raw"}), &[]).unwrap_err(),
            "sessions.open: Enter a host name or IP address."
        );
        assert_eq!(
            resolve_target(&json!({"type":"ssh","host":"h"}), &[]).unwrap_err(),
            "sessions.open: Enter a user name."
        );
        assert!(resolve_target(&json!({"type":"raw","host":"h","port":70000}), &[]).is_err());
    }
}
