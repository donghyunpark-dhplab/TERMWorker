//! What a running script asks the UI to do (`tw.request`), as a typed value.
//!
//! The wire form (kind + args object) is what the React UI receives as `script:request`
//! and what the script prelude sends; [`UiRequest::from_wire`] and [`UiRequest::to_wire`]
//! convert between the two.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::core::Direction;
use crate::hdlc::HdlcConfig;
use crate::logger::LogMode;
use crate::transfer::Protocol;

fn yes() -> bool {
    true
}

fn sixty_seconds() -> u64 {
    60_000
}

/// Requests that need the UI (tabs, dialogs, logging, transfers). The answer is a JSON value
/// (see each variant); dialogs may be answered much later, or with `null` when dismissed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UiRequest {
    /// Open a tab for `target` (a saved session name, quick-connect text, or an object) and,
    /// with `wait`, answer `{ tab, name }` once connected.
    Open {
        tab: String,
        #[serde(default)]
        target: Value,
        #[serde(default = "yes")]
        wait: bool,
        #[serde(default = "sixty_seconds")]
        timeout: u64,
    },
    /// Answer: `[{ tab, name, state }]`.
    List,
    Activate {
        tab: String,
    },
    Close {
        tab: String,
    },
    /// `signal` is `dtr` or `rts`.
    Signal {
        tab: String,
        signal: String,
        value: bool,
    },
    /// Answer: the canonical encoding name.
    Encoding {
        tab: String,
        encoding: String,
    },
    /// `path: None` stops logging. Answer: the log path or `null`.
    Log {
        tab: String,
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<LogMode>,
    },
    /// `config: None` turns HDLC off.
    Hdlc {
        tab: String,
        config: Option<HdlcConfig>,
    },
    /// Run a file transfer; answer: the transfer result.
    Transfer {
        tab: String,
        protocol: Protocol,
        direction: Direction,
        #[serde(default)]
        files: Vec<String>,
        dest: Option<String>,
    },
    /// The status line of the script run (`None` clears it).
    Status {
        text: Option<String>,
    },
    /// PASS or FAIL for the run.
    #[serde(rename = "result")]
    ScriptResult {
        status: String,
        #[serde(default)]
        detail: String,
    },
    /// Answer: a path or `null`.
    OpenFile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default)]
        folder: bool,
    },
    SaveFile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Suggested file name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    Prompt {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Password {
        message: String,
    },
    Confirm {
        message: String,
    },
    Choose {
        message: String,
        #[serde(default)]
        options: Vec<String>,
    },
}

impl UiRequest {
    /// From the prelude's `(kind, args)`.
    pub fn from_wire(kind: &str, args: Value) -> Result<Self, String> {
        let mut obj = match args {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        obj.insert("kind".into(), Value::String(kind.to_string()));
        serde_json::from_value(Value::Object(obj)).map_err(|e| {
            let e = e.to_string();
            if e.contains("unknown variant") {
                format!("Unknown request {kind}")
            } else {
                format!("Bad {kind} request: {e}")
            }
        })
    }

    /// `(kind, args)`: the old `script:request` payload minus run and id.
    pub fn to_wire(&self) -> (String, Value) {
        let mut obj = match serde_json::to_value(self) {
            Ok(Value::Object(o)) => o,
            _ => Map::new(),
        };
        let kind = obj.remove("kind").and_then(|k| k.as_str().map(str::to_owned)).unwrap_or_default();
        (kind, Value::Object(obj))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wire_round_trip() {
        let cases = [
            ("open", json!({"tab":"s1-1","target":"lab","wait":false,"timeout":5000})),
            ("list", json!({})),
            ("activate", json!({"tab":"a"})),
            ("log", json!({"tab":"a","path":null})),
            ("log", json!({"tab":"a","path":"x.log","mode":"raw"})),
            ("hdlc", json!({"tab":"a","config":null})),
            ("transfer", json!({"tab":"a","protocol":"zmodem","direction":"send","files":["f"],"dest":null})),
            ("status", json!({"text":null})),
            ("result", json!({"status":"PASS","detail":"ok"})),
            ("openFile", json!({"folder":true})),
            ("saveFile", json!({"title":"T","name":"n"})),
            ("prompt", json!({"message":"m","value":"v"})),
            ("password", json!({"message":"m"})),
            ("confirm", json!({"message":"m"})),
            ("choose", json!({"message":"m","options":["a","b"]})),
        ];
        for (kind, args) in cases {
            let req = UiRequest::from_wire(kind, args.clone()).unwrap();
            let (k, back) = req.to_wire();
            assert_eq!(k, kind);
            assert_eq!(UiRequest::from_wire(&k, back).unwrap(), req, "{kind}");
        }
    }

    #[test]
    fn defaults_and_errors() {
        assert_eq!(
            UiRequest::from_wire("open", json!({"tab":"t","target":"x"})).unwrap(),
            UiRequest::Open { tab: "t".into(), target: json!("x"), wait: true, timeout: 60_000 }
        );
        assert_eq!(UiRequest::from_wire("list", Value::Null).unwrap(), UiRequest::List);
        assert_eq!(UiRequest::from_wire("nope", json!({})).unwrap_err(), "Unknown request nope");
        assert!(UiRequest::from_wire("signal", json!({"tab":"a"})).unwrap_err().starts_with("Bad signal"));
    }
}
