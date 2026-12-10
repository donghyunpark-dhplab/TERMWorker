//! Minimal XDG Desktop Portal client (Linux) on zbus 6: no libdbus, no GTK, no zenity.
//! `org.freedesktop.portal.FileChooser.OpenFile` (files, and folders with `directory`) and `.SaveFile`.
//! Taken from the client of BLEWorker's egui app (same series), with the folder option added.
//!
//! Portal calls are asynchronous requests: the method returns the object path of an
//! `org.freedesktop.portal.Request`, and the result arrives later as that object's `Response`
//! signal (`u response, a{sv} results`; 0 = success, 1 = cancelled by the user, 2 = other).
//! We pass our own `handle_token`, so the request path is known in advance and the signal
//! subscription is in place before the call (no race with a fast portal).
//!
//! Not run on the Windows PC where this was written: the Ubuntu session builds and tries it.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures_core::Stream;
use zbus::message::Type as MsgType;
use zbus::{Connection, DBusError, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant};

use super::{Filter, Pick};

const DESKTOP_NAME: &str = "org.freedesktop.portal.Desktop";
const DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER_IFACE: &str = "org.freedesktop.portal.FileChooser";
const REQUEST_IFACE: &str = "org.freedesktop.portal.Request";

/// Connecting to the bus and the portal method call itself (not the user's time in the dialog).
const CALL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalError {
    /// No session bus or no portal (or no such portal interface).
    Unavailable(String),
    /// The portal answered but the request failed.
    Failed(String),
}

impl std::fmt::Display for PortalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PortalError::Unavailable(m) => write!(f, "desktop portal unavailable: {m}"),
            PortalError::Failed(m) => write!(f, "desktop portal request failed: {m}"),
        }
    }
}

/// Shows the dialog of `kind` and waits for the answer; blocks the calling thread (a thread of its own).
/// An empty list: the user cancelled. `start`: the folder to start in, or for a save the suggested path.
pub fn pick(kind: Pick, title: &str, start: Option<PathBuf>, filters: &[Filter]) -> Result<Vec<PathBuf>, PortalError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| PortalError::Unavailable(format!("runtime: {e}")))?;
    rt.block_on(async {
        let conn = session().await?;
        match kind {
            Pick::Open { multiple } => open(&conn, title, start.as_deref(), false, multiple, filters).await,
            Pick::Folder => open(&conn, title, start.as_deref(), true, false, filters).await,
            Pick::Save => save(&conn, title, start.as_deref(), filters).await,
        }
    })
}

/// The user's session bus.
async fn session() -> Result<Connection, PortalError> {
    match tokio::time::timeout(CALL_TIMEOUT, Connection::session()).await {
        Ok(Ok(c)) => Ok(c),
        Ok(Err(e)) => Err(PortalError::Unavailable(format!("session bus: {e}"))),
        Err(_) => Err(PortalError::Unavailable("connecting to the session bus timed out".to_owned())),
    }
}

/// `SaveFile`: `suggested` is the folder and file name offered.
async fn save(
    conn: &Connection,
    title: &str,
    suggested: Option<&Path>,
    filters: &[Filter],
) -> Result<Vec<PathBuf>, PortalError> {
    let token = next_token();
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(token.as_str()));
    options.insert("modal", Variant::from(true));
    let name = suggested.and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    options.insert("current_name", Variant::from(name));
    add_filters(&mut options, filters);
    if let Some(dir) = suggested.and_then(Path::parent).filter(|d| !d.as_os_str().is_empty()) {
        options.insert("current_folder", Variant::from(nul_terminated(dir)));
    }
    let body = ("", title, options);
    let (code, results) = request(conn, FILE_CHOOSER_IFACE, "SaveFile", &token, &body).await?;
    chosen_files(code, &results)
}

/// `OpenFile` for one or several files, or one folder (`directory`).
async fn open(
    conn: &Connection,
    title: &str,
    start: Option<&Path>,
    directory: bool,
    multiple: bool,
    filters: &[Filter],
) -> Result<Vec<PathBuf>, PortalError> {
    let token = next_token();
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(token.as_str()));
    options.insert("modal", Variant::from(true));
    options.insert("multiple", Variant::from(multiple));
    if !directory {
        add_filters(&mut options, filters);
    }
    if directory {
        options.insert("directory", Variant::from(true));
    }
    if let Some(dir) = start.filter(|d| d.is_dir()) {
        options.insert("current_folder", Variant::from(nul_terminated(dir)));
    }
    let body = ("", title, options);
    let (code, results) = request(conn, FILE_CHOOSER_IFACE, "OpenFile", &token, &body).await?;
    chosen_files(code, &results)
}

/// The `filters` option `a(sa(us))`: each filter is its name and glob patterns (type 0). A glob is case
/// sensitive, so the upper-case spelling of an extension is listed too. No filters: no option.
fn add_filters(options: &mut HashMap<&str, Variant<'_>>, filters: &[Filter]) {
    if filters.is_empty() {
        return;
    }
    let list: Vec<(String, Vec<(u32, String)>)> = filters
        .iter()
        .map(|f| {
            let globs = if f.exts.is_empty() {
                vec![(0u32, "*".to_string())]
            } else {
                f.exts
                    .iter()
                    .flat_map(|e| {
                        [(0u32, format!("*.{}", e.to_lowercase())), (0u32, format!("*.{}", e.to_uppercase()))]
                    })
                    .collect()
            };
            (f.name.clone(), globs)
        })
        .collect();
    options.insert("filters", Variant::from(list));
}

/// The files of a FileChooser `Response` (`uris`); empty when the user cancelled.
fn chosen_files(code: u32, results: &HashMap<String, OwnedVariant>) -> Result<Vec<PathBuf>, PortalError> {
    match code {
        0 => {
            let uris = results.get("uris").map(|v| all_strings(v)).unwrap_or_default();
            if uris.is_empty() {
                return Err(PortalError::Failed("no file in the response".to_owned()));
            }
            uris.iter()
                .map(|uri| file_uri_to_path(uri).ok_or_else(|| PortalError::Failed(format!("not a local file: {uri}"))))
                .collect()
        }
        1 => Ok(Vec::new()),
        n => Err(PortalError::Failed(format!("response code {n}"))),
    }
}

/// Unique `handle_token` (object-path element: `[A-Za-z0-9_]`).
fn next_token() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!("termworker_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// `/org/freedesktop/portal/desktop/request/SENDER/TOKEN` where SENDER is our unique name
/// without the leading ':' and with '.' replaced by '_'.
pub fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("{DESKTOP_PATH}/request/{sender}/{token}")
}

async fn response_stream(conn: &Connection, path: &str) -> Result<MessageStream, PortalError> {
    let rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface(REQUEST_IFACE)
        .member("Response")
        .path(path.to_owned())
        .build()
        .map_err(|e| PortalError::Failed(format!("match rule: {e}")))?;
    MessageStream::for_match_rule(rule, conn, NonZeroUsize::new(4))
        .await
        .map_err(|e| PortalError::Unavailable(format!("subscribing to the response: {e}")))
}

async fn next(s: &mut Pin<Box<MessageStream>>) -> Option<zbus::Result<Message>> {
    std::future::poll_fn(|cx| s.as_mut().poll_next(cx)).await
}

type Response = (u32, HashMap<String, OwnedVariant>);

/// Calls a portal request method and waits for its `Response`.
async fn request<B>(
    conn: &Connection,
    iface: &str,
    method: &str,
    token: &str,
    body: &B,
) -> Result<Response, PortalError>
where
    B: serde::Serialize + zbus::DynamicType,
{
    let unique = conn
        .unique_name()
        .map(|n| n.to_string())
        .ok_or_else(|| PortalError::Unavailable("not connected to a bus".to_owned()))?;
    let expected = request_path(&unique, token);
    let mut stream = Box::pin(response_stream(conn, &expected).await?);
    let call = conn.call_method(Some(DESKTOP_NAME), DESKTOP_PATH, Some(iface), method, body);
    let reply = match tokio::time::timeout(CALL_TIMEOUT, call).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return Err(map_call_error(e)),
        Err(_) => {
            return Err(PortalError::Unavailable(format!("{method} timed out")));
        }
    };
    let handle: OwnedObjectPath =
        reply.body().deserialize().map_err(|e| PortalError::Failed(format!("{method} reply: {e}")))?;
    if handle.as_str() != expected {
        // Portals older than 0.9 ignore `handle_token`: follow the path they returned.
        log::debug!("portal request path differs from the token's: {}", handle.as_str());
        stream = Box::pin(response_stream(conn, handle.as_str()).await?);
    }
    while let Some(msg) = next(&mut stream).await {
        let Ok(msg) = msg else { continue };
        match msg.body().deserialize::<Response>() {
            Ok(r) => return Ok(r),
            Err(e) => return Err(PortalError::Failed(format!("{method} response: {e}"))),
        }
    }
    Err(PortalError::Failed("connection closed before the response".to_owned()))
}

/// A missing portal (service, object or interface) is "unavailable"; anything else failed.
fn map_call_error(e: zbus::Error) -> PortalError {
    let name = match &e {
        zbus::Error::MethodError(name, _, _) => Some(name.as_str().to_owned()),
        zbus::Error::FDO(fdo) => Some(fdo.name().as_str().to_owned()),
        _ => None,
    };
    match name.as_deref() {
        Some(
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.UnknownMethod"
            | "org.freedesktop.DBus.Error.UnknownInterface"
            | "org.freedesktop.DBus.Error.UnknownObject"
            | "org.freedesktop.DBus.Error.Spawn.ServiceNotFound"
            | "org.freedesktop.DBus.Error.Spawn.ExecFailed"
            | "org.freedesktop.DBus.Error.Spawn.ChildExited",
        ) => PortalError::Unavailable(e.to_string()),
        _ => PortalError::Failed(e.to_string()),
    }
}

/// `ay` path with a trailing NUL, as the portal expects for `current_folder`.
fn nul_terminated(p: &Path) -> Vec<u8> {
    let mut v = p.as_os_str().as_bytes().to_vec();
    v.push(0);
    v
}

/// Every string of an `as` value (looking through `v` wrappers).
fn all_strings(v: &Variant<'_>) -> Vec<String> {
    let mut v = v;
    while let Variant::Variant(b) = v {
        v = b;
    }
    match v {
        Variant::Array(a) => a
            .inner()
            .iter()
            .filter_map(|x| match x {
                Variant::Str(s) => Some(s.as_str().to_owned()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `file:///data/a%20b.csv` → `/data/a b.csv`. Other schemes / hosts → `None`.
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // Only local files: empty host or "localhost".
    let path = if rest.starts_with('/') { rest } else { rest.strip_prefix("localhost")? };
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let s = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(s, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_paths_and_file_uris() {
        assert_eq!(request_path(":1.42", "tok_1"), "/org/freedesktop/portal/desktop/request/1_42/tok_1");
        assert_eq!(file_uri_to_path("file:///data/a%20b.csv"), Some(PathBuf::from("/data/a b.csv")));
        assert_eq!(file_uri_to_path("file://localhost/x/%ED%95%9C.txt"), Some(PathBuf::from("/x/\u{d55c}.txt")));
        assert_eq!(file_uri_to_path("file://host/x"), None);
        assert_eq!(file_uri_to_path("https://x/y"), None);
        assert_eq!(file_uri_to_path("file:///bad%2"), None);
        assert!(next_token() != next_token());
    }

    #[test]
    fn a_cancelled_or_failed_response_maps_to_none_or_an_error() {
        let none = HashMap::new();
        assert_eq!(chosen_files(1, &none), Ok(Vec::new()));
        assert!(matches!(chosen_files(2, &none), Err(PortalError::Failed(_))));
        assert!(matches!(chosen_files(0, &none), Err(PortalError::Failed(_))));
        assert_eq!(nul_terminated(Path::new("/a")), b"/a\0".to_vec());
    }
}
