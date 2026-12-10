//! The network adapters dialog's state and work (0.3.2 `NetConfigDialog.tsx` and `lib/netcfg.ts`): the
//! adapter list, the static address form, DHCP, restoring what was before, and the list of what this app
//! changed (`netcfg.applied` in `settings.json`).
//!
//! Changing an adapter needs administrator rights (UAC on Windows, polkit through nmcli on Linux), so
//! everything that touches the system goes through [`NetBackend`]: [`RealNet`] in the app, a fake in the
//! tests. The calls block (a UAC prompt waits for the user), so they run on a thread of their own and answer
//! through the event bus.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;
use tw_core::tftp::LocalAddress;
use tw_core::Msg;
use tw_model::netcfg::{forget_applied, prune_applied, record_applied, suggest_for, Adapter, Applied, Saved};

use crate::events::{AppEvent, Bus};
use crate::i18n::{t, tf};
use crate::settings_store::SettingsHandle;

/// An adapter after a change, and how it was before.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub adapter: Adapter,
    pub before: Saved,
}

/// What the system offers. Blocking calls.
pub trait NetBackend: Send + Sync {
    /// IPv4 addresses of this PC (for the TFTP panel).
    fn addresses(&self) -> Vec<LocalAddress>;
    fn adapters(&self) -> Vec<Adapter>;
    fn set_static(&self, id: &str, ip: &str, prefix: u8, gateway: Option<&str>) -> Result<Changed, Msg>;
    fn set_dhcp(&self, id: &str, board_link: bool) -> Result<Changed, Msg>;
    fn restore(&self, id: &str, saved: &Saved) -> Result<Adapter, Msg>;
}

/// Same JSON shapes in `tw-core` and `tw-model`: a round trip converts.
fn convert<A: Serialize, B: DeserializeOwned>(a: &A) -> Result<B, Msg> {
    let v = serde_json::to_value(a).map_err(|e| Msg::text(e.to_string()))?;
    serde_json::from_value(v).map_err(|e| Msg::text(e.to_string()))
}

/// The real system: `tw-core`'s netsh / nmcli.
pub struct RealNet;

impl NetBackend for RealNet {
    fn addresses(&self) -> Vec<LocalAddress> {
        tw_core::tftp::local_addresses()
    }

    fn adapters(&self) -> Vec<Adapter> {
        convert(&tw_core::netcfg::adapters()).unwrap_or_default()
    }

    fn set_static(&self, id: &str, ip: &str, prefix: u8, gateway: Option<&str>) -> Result<Changed, Msg> {
        let c = tw_core::netcfg::set_static(id, ip, prefix, gateway)?;
        Ok(Changed { adapter: convert(&c.adapter)?, before: convert(&c.before)? })
    }

    fn set_dhcp(&self, id: &str, board_link: bool) -> Result<Changed, Msg> {
        let c = tw_core::netcfg::set_dhcp(id, board_link)?;
        Ok(Changed { adapter: convert(&c.adapter)?, before: convert(&c.before)? })
    }

    fn restore(&self, id: &str, saved: &Saved) -> Result<Adapter, Msg> {
        let saved: tw_core::netcfg::Saved = convert(saved)?;
        convert(&tw_core::netcfg::restore(id, &saved)?)
    }
}

/// What a change was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Static { ip: String, prefix: u8 },
    Dhcp { board_link: bool },
    Restore,
}

/// Answers of the worker threads.
// One per answer of a worker thread, boxed on its way through the event bus.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum NetEvent {
    Adapters(Vec<Adapter>),
    Done { id: String, name: String, what: What, result: Result<(Adapter, Option<Saved>), Msg> },
}

/// The static address form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticForm {
    pub board: String,
    pub ip: String,
    pub prefix: u8,
    pub gateway: String,
}

impl StaticForm {
    /// Starts from the adapter's own static address, if it has one.
    pub fn for_adapter(a: &Adapter) -> StaticForm {
        let current = a.addresses.first().filter(|_| a.dhcp == Some(false));
        StaticForm {
            board: String::new(),
            ip: current.map(|c| c.ip.clone()).unwrap_or_default(),
            prefix: current.map_or(24, |c| c.prefix),
            gateway: String::new(),
        }
    }

    /// The board's IP was typed: the PC address and prefix follow when it is a full address.
    pub fn board_changed(&mut self) {
        if let Some(s) = suggest_for(&self.board) {
            self.ip = s;
            self.prefix = 24;
        }
    }

    pub fn suggestion(&self) -> Option<String> {
        suggest_for(&self.board)
    }
}

/// The form's first problem, as a dictionary key (the core's own messages are English).
pub fn form_error(f: &StaticForm) -> Option<&'static str> {
    let Ok(addr) = f.ip.trim().parse::<Ipv4Addr>() else { return Some("netcfg.err_ip") };
    if !(1..=30).contains(&f.prefix) {
        return Some("netcfg.err_prefix");
    }
    if addr.is_unspecified() || addr.is_loopback() || addr.is_multicast() || addr.is_broadcast() {
        return Some("netcfg.err_ip_unusable");
    }
    let mask = u32::from(tw_core::netcfg::mask_of(f.prefix));
    let host = u32::from(addr) & !mask;
    if host == 0 || host == !mask {
        return Some("netcfg.err_ip_network");
    }
    let gw = f.gateway.trim();
    if !gw.is_empty() {
        let Ok(g) = gw.parse::<Ipv4Addr>() else { return Some("netcfg.err_gateway") };
        if u32::from(g) & mask != u32::from(addr) & mask {
            return Some("netcfg.err_gateway_subnet");
        }
    }
    None
}

/// A change that waits for the user's yes (a confirmation window).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    /// A static address that cuts the adapter's gateway.
    Static { id: String, ip: String, prefix: u8, gateway: Option<String> },
    /// DHCP without a default route on the only uplink.
    Dhcp { id: String, board_link: bool },
}

/// "192.168.1.10/24  192.168.1.11/24".
pub fn addresses_text(a: &Adapter, sep: &str) -> String {
    a.addresses.iter().map(|x| format!("{}/{}", x.ip, x.prefix)).collect::<Vec<_>>().join(sep)
}

/// The words of an adapter's way of getting its address.
pub fn method_label(method: &str) -> String {
    match method {
        "dhcp" => crate::text::DHCP,
        "manual" => t("netcfg.method_static"),
        "link-local" => t("netcfg.method_link_local"),
        "shared" => t("netcfg.method_shared"),
        "disabled" => t("netcfg.method_disabled"),
        "none" => t("netcfg.method_none"),
        "unknown" => t("netcfg.method_unknown"),
        other => return other.to_string(),
    }
    .to_string()
}

/// "static 192.168.1.10/24", "DHCP", "Link-local".
pub fn describe_saved(s: &Saved) -> String {
    if s.method == "manual" {
        let list =
            if s.addresses.is_empty() { t("netcfg.no_address_paren").to_string() } else { s.addresses.join(", ") };
        return tf("netcfg.saved_static", &[("addresses", &list)]);
    }
    method_label(&s.method)
}

/// The dialog.
pub struct NetcfgDialog {
    pub adapters: Option<Vec<Adapter>>,
    /// The adapter whose static form is open.
    pub editing: Option<String>,
    pub form: StaticForm,
    /// The adapter a change is running on (the system may be waiting for the user).
    pub busy: Option<String>,
    pub error: Option<String>,
    pub done: Option<String>,
    /// Per adapter: DHCP from a board gives no default route or DNS (on unless unticked).
    pub no_route: HashMap<String, bool>,
    pub confirm: Option<Pending>,
    pub open: bool,
    /// Set when an adapter changed: the TFTP panel looks at the addresses again.
    pub changed: bool,
    focus_ip: Option<String>,
    /// When to look at the adapters again after a change (a DHCP lease takes a few seconds).
    reloads: Vec<Instant>,
    /// The change whose result line is updated when an address arrives: adapter id, name, what.
    watch: Option<(String, String, String)>,
    net: Arc<dyn NetBackend>,
    bus: Bus,
    settings: SettingsHandle,
}

impl NetcfgDialog {
    /// Opens the dialog and reads the adapters. `focus_ip`: the adapter with this address opens its form.
    pub fn open(net: Arc<dyn NetBackend>, bus: Bus, settings: SettingsHandle, focus_ip: Option<String>) -> Self {
        let d = NetcfgDialog {
            adapters: None,
            editing: None,
            form: StaticForm { board: String::new(), ip: String::new(), prefix: 24, gateway: String::new() },
            busy: None,
            error: None,
            done: None,
            no_route: HashMap::new(),
            confirm: None,
            open: true,
            changed: false,
            focus_ip,
            reloads: Vec::new(),
            watch: None,
            net,
            bus,
            settings,
        };
        d.reload();
        d
    }

    fn reload(&self) {
        let (net, bus) = (self.net.clone(), self.bus.clone());
        std::thread::spawn(move || {
            let list = net.adapters();
            bus.send(AppEvent::Net(Box::new(NetEvent::Adapters(list))));
        });
    }

    /// What this app changed and not yet put back.
    pub fn applied(&self) -> Vec<Applied> {
        self.settings.get(|s| s.netcfg.applied.clone())
    }

    pub fn board_link(&self, id: &str) -> bool {
        self.no_route.get(id).copied().unwrap_or(true)
    }

    pub fn start_edit(&mut self, id: &str) {
        if let Some(a) = self.adapters.as_ref().and_then(|l| l.iter().find(|a| a.id == id)) {
            self.form = StaticForm::for_adapter(a);
            self.editing = Some(id.to_string());
        }
    }

    fn adapter(&self, id: &str) -> Option<&Adapter> {
        self.adapters.as_ref()?.iter().find(|a| a.id == id)
    }

    /// [Apply] of the form: a gateway on the adapter that the form drops needs the user's yes first.
    pub fn apply_form(&mut self, id: &str) {
        if form_error(&self.form).is_some() {
            return;
        }
        let ip = self.form.ip.trim().to_string();
        let prefix = self.form.prefix;
        let gateway = Some(self.form.gateway.trim().to_string()).filter(|g| !g.is_empty());
        let has_gateway = self.adapter(id).is_some_and(|a| !a.gateways.is_empty());
        if has_gateway && gateway.is_none() {
            self.confirm = Some(Pending::Static { id: id.to_string(), ip, prefix, gateway });
        } else {
            self.run_static(id, ip, prefix, gateway);
        }
    }

    /// [Use DHCP]: without a default route on the PC's only uplink needs the user's yes first.
    pub fn use_dhcp(&mut self, id: &str) {
        let board_link = self.board_link(id);
        let uplinks: Vec<&Adapter> =
            self.adapters.iter().flatten().filter(|a| a.connected && !a.gateways.is_empty()).collect();
        if board_link && uplinks.len() == 1 && uplinks[0].id == id {
            self.confirm = Some(Pending::Dhcp { id: id.to_string(), board_link });
        } else {
            self.run_dhcp(id, board_link);
        }
    }

    pub fn answer_confirm(&mut self, yes: bool) {
        let Some(p) = self.confirm.take() else { return };
        if !yes {
            return;
        }
        match p {
            Pending::Static { id, ip, prefix, gateway } => self.run_static(&id, ip, prefix, gateway),
            Pending::Dhcp { id, board_link } => self.run_dhcp(&id, board_link),
        }
    }

    pub fn restore(&mut self, id: &str) {
        let Some(applied) = self.applied().into_iter().find(|x| x.id == id) else { return };
        let name = self.adapter(id).map_or_else(|| applied.name.clone(), |a| a.name.clone());
        self.begin(id, &name);
        let (net, bus, id) = (self.net.clone(), self.bus.clone(), id.to_string());
        std::thread::spawn(move || {
            let result = net.restore(&id, &applied.before).map(|a| (a, None));
            bus.send(AppEvent::Net(Box::new(NetEvent::Done { id, name, what: What::Restore, result })));
        });
    }

    fn run_static(&mut self, id: &str, ip: String, prefix: u8, gateway: Option<String>) {
        let name = self.adapter(id).map_or_else(|| id.to_string(), |a| a.name.clone());
        self.begin(id, &name);
        let (net, bus, id) = (self.net.clone(), self.bus.clone(), id.to_string());
        std::thread::spawn(move || {
            let result = net.set_static(&id, &ip, prefix, gateway.as_deref()).map(|c| (c.adapter, Some(c.before)));
            bus.send(AppEvent::Net(Box::new(NetEvent::Done { id, name, what: What::Static { ip, prefix }, result })));
        });
    }

    fn run_dhcp(&mut self, id: &str, board_link: bool) {
        let name = self.adapter(id).map_or_else(|| id.to_string(), |a| a.name.clone());
        self.begin(id, &name);
        let (net, bus, id) = (self.net.clone(), self.bus.clone(), id.to_string());
        std::thread::spawn(move || {
            let result = net.set_dhcp(&id, board_link).map(|c| (c.adapter, Some(c.before)));
            bus.send(AppEvent::Net(Box::new(NetEvent::Done { id, name, what: What::Dhcp { board_link }, result })));
        });
    }

    fn begin(&mut self, id: &str, _name: &str) {
        self.error = None;
        self.done = None;
        self.busy = Some(id.to_string());
    }

    /// An answer of a worker thread.
    pub fn on_event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Adapters(list) => self.on_adapters(list),
            NetEvent::Done { id, name, what, result } => {
                self.busy = None;
                match result {
                    Ok((adapter, before)) => self.on_done(&id, &name, &what, &adapter, before),
                    Err(e) => self.error = Some(format!("{name}: {}", crate::i18n::msg(&e))),
                }
                self.changed = true;
                self.reload();
            }
        }
    }

    fn on_adapters(&mut self, list: Vec<Adapter>) {
        // Forget what is no longer on a static address (changed outside this app).
        let stale = self.settings.get(|s| prune_applied(&mut s.netcfg.applied.clone(), &list));
        if stale {
            let _ = self.settings.update(|s| {
                prune_applied(&mut s.netcfg.applied, &list);
            });
        }
        if let Some(ip) = self.focus_ip.take() {
            if let Some(a) = list.iter().find(|a| a.addresses.iter().any(|x| x.ip == ip)) {
                self.form = StaticForm::for_adapter(a);
                self.editing = Some(a.id.clone());
            }
        }
        // A change waiting for its address: say it once it is there.
        if let Some((id, name, what)) = self.watch.clone() {
            if let Some(a) = list.iter().find(|a| a.id == id) {
                if !a.addresses.is_empty() {
                    self.done = Some(tf(
                        "netcfg.done_now",
                        &[("name", &name), ("what", &what), ("addresses", &addresses_text(a, ", "))],
                    ));
                    self.watch = None;
                }
            }
        }
        self.adapters = Some(list);
    }

    fn on_done(&mut self, id: &str, name: &str, what: &What, adapter: &Adapter, before: Option<Saved>) {
        let saved = self.settings.update(|s| match (what, before) {
            (What::Static { ip, prefix }, Some(before)) => {
                record_applied(&mut s.netcfg.applied, id, name, ip, *prefix, before)
            }
            _ => forget_applied(&mut s.netcfg.applied, id),
        });
        if let Err(e) = saved {
            self.error = Some(tf("netcfg.err_save", &[("reason", &crate::i18n::model_msg(&e))]));
        }
        let what_text = what_text(what);
        let ips = addresses_text(adapter, ", ");
        self.done = Some(if ips.is_empty() {
            tf("netcfg.done_wait", &[("name", name), ("what", &what_text)])
        } else {
            tf("netcfg.done_now", &[("name", name), ("what", &what_text), ("addresses", &ips)])
        });
        self.watch = Some((id.to_string(), name.to_string(), what_text));
        self.editing = None;
        let now = Instant::now();
        self.reloads = vec![now + Duration::from_secs(3), now + Duration::from_secs(8)];
    }

    /// Once per frame: looks at the adapters again when a reload is due.
    pub fn tick(&mut self, ctx: &eframe::egui::Context) {
        if self.reloads.is_empty() {
            return;
        }
        let now = Instant::now();
        if self.reloads.iter().any(|t| *t <= now) {
            self.reloads.retain(|t| *t > now);
            self.reload();
            self.changed = true;
        }
        if let Some(next) = self.reloads.iter().min() {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }
}

fn what_text(what: &What) -> String {
    match what {
        What::Static { ip, prefix } => tf("netcfg.what_static", &[("ip", ip), ("prefix", &prefix.to_string())]),
        What::Dhcp { board_link: true } => t("netcfg.what_dhcp_board").to_string(),
        What::Dhcp { board_link: false } => crate::text::DHCP.to_string(),
        What::Restore => t("netcfg.what_restored").to_string(),
    }
}

#[cfg(test)]
pub mod fake {
    //! A fake system for the tests: it records what was asked and changes nothing.

    use std::sync::Mutex;

    use tw_model::netcfg::IfAddress;

    use super::*;

    #[derive(Default)]
    pub struct FakeNet {
        pub adapters: Mutex<Vec<Adapter>>,
        pub addresses: Mutex<Vec<LocalAddress>>,
        /// What was asked: "static id ip/prefix gw", "dhcp id board", "restore id".
        pub calls: Mutex<Vec<String>>,
        pub fail: Mutex<Option<String>>,
    }

    pub fn adapter(id: &str, name: &str, method: &str, ip: Option<&str>, gateway: Option<&str>) -> Adapter {
        Adapter {
            id: id.into(),
            name: name.into(),
            description: format!("{name} controller"),
            method: method.into(),
            dhcp: Some(method == "dhcp"),
            connected: true,
            addresses: ip.map(|ip| IfAddress { ip: ip.into(), prefix: 24 }).into_iter().collect(),
            gateways: gateway.map(String::from).into_iter().collect(),
            wireless: false,
        }
    }

    pub fn local(name: &str, ip: &str) -> LocalAddress {
        LocalAddress { name: name.into(), ip: ip.into(), prefix: 24, link_local: ip.starts_with("169.254.") }
    }

    impl FakeNet {
        fn find(&self, id: &str) -> Option<Adapter> {
            self.adapters.lock().unwrap().iter().find(|a| a.id == id).cloned()
        }
    }

    impl NetBackend for FakeNet {
        fn addresses(&self) -> Vec<LocalAddress> {
            self.addresses.lock().unwrap().clone()
        }
        fn adapters(&self) -> Vec<Adapter> {
            self.adapters.lock().unwrap().clone()
        }
        fn set_static(&self, id: &str, ip: &str, prefix: u8, gateway: Option<&str>) -> Result<Changed, Msg> {
            self.calls.lock().unwrap().push(format!("static {id} {ip}/{prefix} {}", gateway.unwrap_or("-")));
            if let Some(e) = self.fail.lock().unwrap().clone() {
                return Err(Msg::text(e));
            }
            let before_adapter = self.find(id).ok_or_else(|| Msg::text("no such adapter"))?;
            let mut after = before_adapter.clone();
            after.method = "manual".into();
            after.dhcp = Some(false);
            after.addresses = vec![IfAddress { ip: ip.into(), prefix }];
            after.gateways = gateway.map(String::from).into_iter().collect();
            let before = Saved {
                method: before_adapter.method,
                addresses: Vec::new(),
                gateway: None,
                connection: None,
                never_default: None,
                ignore_auto_dns: None,
                metric: None,
            };
            *self.adapters.lock().unwrap() = vec![after.clone()];
            Ok(Changed { adapter: after, before })
        }
        fn set_dhcp(&self, id: &str, board_link: bool) -> Result<Changed, Msg> {
            self.calls.lock().unwrap().push(format!("dhcp {id} {}", if board_link { "board" } else { "normal" }));
            let a = self.find(id).ok_or_else(|| Msg::text("no such adapter"))?;
            let mut after = a.clone();
            after.method = "dhcp".into();
            after.dhcp = Some(true);
            after.addresses.clear();
            let before = Saved {
                method: a.method,
                addresses: Vec::new(),
                gateway: None,
                connection: None,
                never_default: None,
                ignore_auto_dns: None,
                metric: None,
            };
            *self.adapters.lock().unwrap() = vec![after.clone()];
            Ok(Changed { adapter: after, before })
        }
        fn restore(&self, id: &str, saved: &Saved) -> Result<Adapter, Msg> {
            self.calls.lock().unwrap().push(format!("restore {id} {}", saved.method));
            let mut a = self.find(id).ok_or_else(|| Msg::text("no such adapter"))?;
            a.method = saved.method.clone();
            *self.adapters.lock().unwrap() = vec![a.clone()];
            Ok(a)
        }
    }
}
