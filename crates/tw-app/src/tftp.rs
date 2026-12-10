//! The TFTP panel's state and work (0.3.2 `lib/tftp.ts`): the server of `tw-core`, its transfers, this PC's
//! addresses (watched every 3 s while the panel is open or the server runs), the files of the folder and the
//! settings (`tftp` in `settings.json`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use tw_core::tftp::{LocalAddress, ServerStatus, TftpConfig, TftpEvent, TransferInfo, TransferState};
use tw_core::{Core, FileEntry};

use crate::events::{Bus, FilePurpose};
use crate::files;
use crate::i18n::t;
use crate::netcfg::NetBackend;
use crate::settings_store::SettingsHandle;

/// How often this PC's addresses are looked at.
pub const POLL: Duration = Duration::from_secs(3);
/// How long a "Copied" stays.
pub const COPIED_FOR: Duration = Duration::from_millis(1500);
/// The newest transfers kept.
const KEEP_TRANSFERS: usize = 100;

/// What the panel asks of the window around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outward {
    /// Type this into the active terminal (like a paste; the user presses Enter).
    Type(String),
    /// Open the adapters dialog, on the adapter with this address when given.
    Adapters(Option<String>),
}

pub struct TftpModel {
    pub open: bool,
    pub status: ServerStatus,
    pub transfers: Vec<TransferInfo>,
    pub addresses: Vec<LocalAddress>,
    pub files: Vec<FileEntry>,
    pub error: Option<String>,
    pub folder: String,
    pub port_text: String,
    pub allow_upload: bool,
    /// Listen on one address only (all when `None`); the tests use 127.0.0.1.
    pub bind: Option<String>,
    /// What was last copied and when ("Copied" shows for a moment).
    pub copied: Option<(String, Instant)>,
    /// The addresses when the server started; a later change is worth a warning.
    started_with: Option<Vec<String>>,
    last_poll: Option<Instant>,
    loaded: bool,
    core: Core,
    bus: Bus,
    settings: SettingsHandle,
    net: Arc<dyn NetBackend>,
}

impl TftpModel {
    pub fn new(core: Core, bus: Bus, settings: SettingsHandle, net: Arc<dyn NetBackend>) -> TftpModel {
        TftpModel {
            open: false,
            status: ServerStatus::default(),
            transfers: Vec::new(),
            addresses: Vec::new(),
            files: Vec::new(),
            error: None,
            folder: String::new(),
            port_text: String::new(),
            allow_upload: false,
            bind: None,
            copied: None,
            started_with: None,
            last_poll: None,
            loaded: false,
            core,
            bus,
            settings,
            net,
        }
    }

    /// Opens or closes the panel; the first opening reads the settings (and makes the default folder).
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        if open {
            self.load();
            self.refresh();
        }
    }

    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let s = self.settings.get(|s| s.tftp.clone());
        self.folder = s.folder;
        self.port_text = s.port.to_string();
        self.allow_upload = s.allow_upload;
        if self.folder.is_empty() {
            // Chosen by hand when the default folder cannot be made.
            if let Ok(dir) = self.core.tftp_default_folder() {
                self.folder = dir;
                self.save();
            }
        }
    }

    fn save(&mut self) {
        let (folder, allow, port) = (self.folder.clone(), self.allow_upload, self.port());
        let result = self.settings.update(|s| {
            s.tftp.folder = folder;
            s.tftp.allow_upload = allow;
            if let Some(p) = port {
                s.tftp.port = p;
            }
        });
        if let Err(e) = result {
            self.error = Some(crate::i18n::model_msg(&e));
        }
    }

    /// The typed port, when it is a port.
    pub fn port(&self) -> Option<u16> {
        self.port_text.trim().parse::<u16>().ok().filter(|p| *p > 0)
    }

    /// The port in use, else the one set.
    pub fn shown_port(&self) -> u16 {
        self.status.port.or(self.port()).unwrap_or(tw_model::tftp::DEFAULT_PORT)
    }

    /// The adapters this app gave a static address and has not put back.
    pub fn applied(&self) -> Vec<tw_model::netcfg::Applied> {
        self.settings.get(|s| s.netcfg.applied.clone())
    }

    pub fn running(&self) -> bool {
        self.status.running
    }

    pub fn active_count(&self) -> usize {
        self.transfers.iter().filter(|x| x.state == TransferState::Running).count()
    }

    /// Why [Start] cannot be pressed, as a dictionary key.
    pub fn start_blocked(&self) -> Option<&'static str> {
        if self.folder.is_empty() {
            Some("tftp.blocked_folder")
        } else if self.port().is_none() {
            Some("tftp.blocked_port")
        } else {
            None
        }
    }

    /// Reads the server's state and the folder's files again.
    pub fn refresh(&mut self) {
        self.status = self.core.tftp().status();
        self.transfers = self.core.tftp().transfers();
        self.addresses = self.net.addresses();
        if self.status.running && self.started_with.is_none() {
            self.started_with = Some(self.addresses.iter().map(|a| a.ip.clone()).collect());
        }
        self.load_files();
    }

    pub fn load_files(&mut self) {
        let folder = self.status.config.as_ref().map_or(self.folder.clone(), |c| c.folder.clone());
        if folder.is_empty() {
            return;
        }
        self.files = self.core.tftp_list_files(&folder).unwrap_or_default();
    }

    pub fn start(&mut self) {
        self.error = None;
        let Some(port) = self.port() else { return };
        let config =
            TftpConfig { folder: self.folder.clone(), port, allow_upload: self.allow_upload, bind: self.bind.clone() };
        match self.core.tftp_start(config) {
            Ok(status) => {
                self.status = status;
                self.addresses = self.net.addresses();
                self.started_with = Some(self.addresses.iter().map(|a| a.ip.clone()).collect());
                self.save();
            }
            Err(e) => self.error = Some(crate::i18n::msg(&e)),
        }
        self.load_files();
    }

    pub fn stop(&mut self) {
        self.error = None;
        self.core.tftp_stop();
        self.status = ServerStatus::default();
        self.started_with = None;
    }

    /// An event of the server.
    pub fn on_event(&mut self, ev: TftpEvent) {
        match ev {
            TftpEvent::Status { status } => {
                if !status.running {
                    self.started_with = None;
                }
                self.status = status;
            }
            TftpEvent::Transfer { transfer } => {
                let upload_done = transfer.upload && transfer.state == TransferState::Done;
                match self.transfers.iter().position(|x| x.id == transfer.id) {
                    Some(i) => self.transfers[i] = transfer,
                    None => {
                        self.transfers.push(transfer);
                        let extra = self.transfers.len().saturating_sub(KEEP_TRANSFERS);
                        self.transfers.drain(..extra);
                    }
                }
                if upload_done {
                    self.load_files();
                }
            }
        }
    }

    pub fn clear_finished(&mut self) {
        self.transfers.retain(|x| x.state == TransferState::Running);
    }

    // ---- settings the panel edits

    pub fn set_port_text(&mut self, text: String) {
        self.port_text = text;
        if self.port().is_some() {
            self.save();
        }
    }

    pub fn set_allow_upload(&mut self, on: bool) {
        self.allow_upload = on;
        self.save();
    }

    /// [Change…]: asks for the folder.
    pub fn choose_folder(&self) {
        let start = Some(self.folder.clone()).filter(|f| !f.is_empty()).map(std::path::PathBuf::from);
        files::pick_folder(&self.bus, t("tftp.folder_title"), start, files::one(FilePurpose::TftpFolder));
    }

    /// The folder was chosen: it is kept, and a running server serves it from now on.
    pub fn set_folder(&mut self, path: &std::path::Path) {
        self.folder = path.display().to_string();
        self.save();
        let was_running = self.running();
        if was_running {
            self.stop();
            self.start();
        } else {
            self.load_files();
        }
    }

    // ---- addresses

    /// Looks at this PC's addresses every [`POLL`] while the panel is open or the server runs. Called every
    /// frame by the window; `force` looks now (an adapter was changed).
    pub fn tick(&mut self, ctx: &Context, force: bool) {
        if let Some((_, at)) = &self.copied {
            let left = COPIED_FOR.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.copied = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if !(self.open || self.running()) {
            self.last_poll = None;
            return;
        }
        let due = self.last_poll.is_none_or(|t| t.elapsed() >= POLL);
        if due || force {
            self.last_poll = Some(Instant::now());
            let next = self.net.addresses();
            let key = |l: &[LocalAddress]| l.iter().map(|a| format!("{}={}", a.name, a.ip)).collect::<Vec<_>>();
            if key(&next) != key(&self.addresses) {
                self.addresses = next;
            }
        }
        ctx.request_repaint_after(POLL.saturating_sub(self.last_poll.map_or(Duration::ZERO, |t| t.elapsed())));
    }

    /// The addresses the server had when it started that this PC no longer has.
    pub fn lost_addresses(&self) -> Vec<String> {
        let Some(started) = self.started_with.as_ref().filter(|_| self.running()) else { return Vec::new() };
        started.iter().filter(|ip| !self.addresses.iter().any(|a| &a.ip == *ip)).cloned().collect()
    }

    /// What a U-Boot prompt needs to fetch from this PC at `a`. A 169.254.x.x address (no DHCP) also needs
    /// the board on that network: its own address and netmask.
    pub fn uboot_command(&self, a: &LocalAddress) -> String {
        uboot_command(a, self.shown_port())
    }

    /// Copies `text` and shows "Copied" for a moment.
    pub fn copy(&mut self, ctx: &Context, text: &str) {
        ctx.copy_text(text.to_string());
        self.copied = Some((text.to_string(), Instant::now()));
        ctx.request_repaint_after(COPIED_FOR);
    }

    pub fn is_copied(&self, text: &str) -> bool {
        self.copied.as_ref().is_some_and(|(c, _)| c == text)
    }
}

pub fn uboot_command(a: &LocalAddress, port: u16) -> String {
    let mut parts: Vec<String> = Vec::new();
    if a.link_local {
        let o: Vec<u32> = a.ip.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        if o.len() == 4 {
            let board = if o[3] == 10 { 11 } else { 10 };
            parts.push(format!("setenv ipaddr {}.{}.{}.{board}", o[0], o[1], o[2]));
            parts.push("setenv netmask 255.255.0.0".to_string());
        }
    }
    parts.push(format!("setenv serverip {}", a.ip));
    if port != tw_model::tftp::DEFAULT_PORT {
        parts.push(format!("setenv tftpdstp {port}"));
    }
    parts.join("; ")
}

/// "12 B", "3.4 KB", "56 MB".
pub fn format_bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut v = n as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", units[i])
    } else {
        format!("{} {}", v.round(), units[i])
    }
}

/// The speed of a transfer, empty before it has run for a moment.
pub fn rate(x: &TransferInfo) -> String {
    if x.elapsed_ms < 200 || x.bytes == 0 {
        return String::new();
    }
    format!("{}/s", format_bytes(x.bytes * 1000 / x.elapsed_ms))
}

/// The local time of day of a transfer's start.
pub fn clock(started_ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(started_ms as i64)
        .single()
        .map(|t| t.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netcfg::fake::local;

    #[test]
    fn the_uboot_command_follows_the_address() {
        assert_eq!(uboot_command(&local("eth0", "192.168.1.100"), 69), "setenv serverip 192.168.1.100");
        assert_eq!(
            uboot_command(&local("eth0", "192.168.1.100"), 6969),
            "setenv serverip 192.168.1.100; setenv tftpdstp 6969"
        );
        // No DHCP: the board needs an address on the same network.
        assert_eq!(
            uboot_command(&local("eth0", "169.254.3.4"), 69),
            "setenv ipaddr 169.254.3.10; setenv netmask 255.255.0.0; setenv serverip 169.254.3.4"
        );
        assert!(uboot_command(&local("eth0", "169.254.3.10"), 69).contains("setenv ipaddr 169.254.3.11"));
    }

    #[test]
    fn sizes_and_speeds_read_as_in_0_3_2() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(20 * 1024), "20 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        let mut x = TransferInfo {
            id: 1,
            peer: "p".into(),
            file: "f".into(),
            upload: false,
            size: Some(10),
            bytes: 2048,
            block_size: 512,
            state: TransferState::Running,
            error: None,
            started: 0,
            elapsed_ms: 100,
        };
        assert_eq!(rate(&x), "", "too early");
        x.elapsed_ms = 1000;
        assert_eq!(rate(&x), "2.0 KB/s");
        x.bytes = 0;
        assert_eq!(rate(&x), "");
    }
}
