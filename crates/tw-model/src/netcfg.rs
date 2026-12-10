//! PC network adapter bookkeeping: the pure parts of `src/lib/netcfg.ts`
//! (lines 1-138). The adapter commands (netsh / nmcli) stay with the backend;
//! what TermWorker changed is remembered here with the exact setting before, so
//! the panel can remind and undo. The list is `netcfg.applied` in `settings.json`
//! (was localStorage `termworker.netcfg.applied`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IfAddress {
    pub ip: String,
    pub prefix: u8,
}

/// An adapter as the backend lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    pub id: String,
    pub name: String,
    pub description: String,
    /// "dhcp", "manual", "link-local", "shared", "disabled", "none", "unknown" or other.
    pub method: String,
    pub dhcp: Option<bool>,
    /// A cable / link is there.
    pub connected: bool,
    pub addresses: Vec<IfAddress>,
    pub gateways: Vec<String>,
    pub wireless: bool,
}

/// How an adapter was set up, to put it back exactly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub method: String,
    /// "ip/prefix"
    pub addresses: Vec<String>,
    pub gateway: Option<String>,
    /// Linux: the NetworkManager connection; `None` when there was none.
    pub connection: Option<String>,
    #[serde(default)]
    pub never_default: Option<bool>,
    #[serde(default)]
    pub ignore_auto_dns: Option<bool>,
    /// Windows interface metric: "auto" or a number.
    #[serde(default)]
    pub metric: Option<String>,
}

/// An adapter TermWorker gave a static address, and how it was before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub prefix: u8,
    pub before: Saved,
}

pub const METHOD_LABELS: [(&str, &str); 7] = [
    ("dhcp", "DHCP"),
    ("manual", "Static"),
    ("link-local", "Link-local"),
    ("shared", "Shared"),
    ("disabled", "IPv4 off"),
    ("none", "Not set up"),
    ("unknown", "Unknown"),
];

pub fn method_label(m: &str) -> String {
    METHOD_LABELS.iter().find(|(k, _)| *k == m).map_or_else(|| m.to_string(), |(_, l)| l.to_string())
}

/// "static 192.168.1.10/24", "DHCP", "Link-local".
pub fn describe_saved(s: &Saved) -> String {
    if s.method == "manual" {
        let a = if s.addresses.is_empty() { "(no address)".to_string() } else { s.addresses.join(", ") };
        return format!("static {a}");
    }
    method_label(&s.method)
}

/// The prefix choices of the dialog: (prefix, label).
pub const PREFIXES: [(u8, &str); 3] = [(24, "/24 (255.255.255.0)"), (16, "/16 (255.255.0.0)"), (8, "/8 (255.0.0.0)")];

/// The saved list from the JSON of `netcfg.applied`: entries without a
/// `before.method` (from before the exact setting was kept) are dropped.
pub fn applied_from_value(v: &Value) -> Vec<Applied> {
    v.as_array()
        .map(|list| list.iter().filter_map(|x| serde_json::from_value::<Applied>(x.clone()).ok()).collect())
        .unwrap_or_default()
}

/// After `setStatic`: remember the adapter. The first "before" is kept: that is
/// what the user had.
pub fn record_applied(list: &mut Vec<Applied>, adapter_id: &str, name: &str, ip: &str, prefix: u8, reported: Saved) {
    let before = list.iter().find(|x| x.id == adapter_id).map_or(reported, |x| x.before.clone());
    list.retain(|x| x.id != adapter_id);
    list.push(Applied { id: adapter_id.to_string(), name: name.to_string(), ip: ip.to_string(), prefix, before });
}

/// After `setDhcp` or `restore`: forget the adapter.
pub fn forget_applied(list: &mut Vec<Applied>, adapter_id: &str) {
    list.retain(|x| x.id != adapter_id);
}

/// Forget adapters that are no longer on a static address (changed outside
/// TermWorker). An adapter that is not listed any more is kept. Returns whether
/// the list changed.
pub fn prune_applied(list: &mut Vec<Applied>, adapters: &[Adapter]) -> bool {
    let before = list.len();
    list.retain(|x| adapters.iter().find(|a| a.id == x.id).is_none_or(|a| a.method == "manual"));
    list.len() != before
}

/// A PC address on the board's /24: .100, or .101 when the board is .100.
pub fn suggest_for(board: &str) -> Option<String> {
    let parts: Vec<&str> = board.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut n = [0u32; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        n[i] = p.parse().ok()?;
        if n[i] > 255 {
            return None;
        }
    }
    let last = if n[3] == 100 { 101 } else { 100 };
    Some(format!("{}.{}.{}.{last}", parts[0], parts[1], parts[2]))
}
