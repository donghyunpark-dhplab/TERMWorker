//! Screen tests of the T3 tools: the TFTP panel and the network adapters dialog, in both languages.
//! The TFTP server listens on 127.0.0.1 on a free high port; the adapters are a fake that records what
//! it was asked: no adapter of this PC is ever changed, and no UAC prompt can appear.

use std::io::Read;
use std::net::{TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, vec2, Context, Event, FullOutput, Modifiers, Vec2};
use tw_core::tftp::TransferState;
use tw_core::transport::LinkState;
use tw_model::netcfg::Adapter;
use tw_model::profiles::{new_id, parse_quick_connect, profile_from_connection};
use tw_model::settings::{self, Settings};

use super::*;
use crate::i18n::{self, Lang};
use crate::netcfg::fake::{adapter, local, FakeNet};
use crate::testkit::{self, button, has_text};
use crate::text;

const WINDOW: Vec2 = vec2(1200.0, 760.0);
const MIN_WINDOW: Vec2 = vec2(720.0, 420.0);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tw-tools-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct T {
    ctx: Context,
    app: App,
    size: Vec2,
    out: FullOutput,
    dir: PathBuf,
    net: Arc<FakeNet>,
    port: u16,
}

impl T {
    fn new(
        size: Vec2,
        addresses: &[(&str, &str)],
        adapters: Vec<Adapter>,
        applied: Vec<tw_model::netcfg::Applied>,
    ) -> T {
        let dir = tmp_dir("app");
        let share = dir.join("share");
        std::fs::create_dir_all(&share).unwrap();
        std::fs::write(share.join("fw.bin"), vec![7u8; 2048]).unwrap();
        let port = free_udp_port();
        let mut s = Settings::default();
        s.tftp.folder = share.display().to_string();
        s.tftp.port = port;
        s.netcfg.applied = applied;
        settings::save(&dir, &s).unwrap();
        let net = Arc::new(FakeNet::default());
        *net.addresses.lock().unwrap() = addresses.iter().map(|(n, ip)| local(n, ip)).collect();
        *net.adapters.lock().unwrap() = adapters;
        let ctx = testkit::ctx();
        let mut app = App::with_net(&ctx, dir.clone(), net.clone());
        app.tftp.bind = Some("127.0.0.1".into());
        let mut t = T { ctx, app, size, out: FullOutput::default(), dir, net, port };
        t.settle();
        t
    }

    fn run(&mut self, events: Vec<Event>) {
        let app = &mut self.app;
        self.out = testkit::frame(&self.ctx, self.size, events, |ui| app.show(ui));
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.run(Vec::new());
        }
    }

    fn click(&mut self, name: &str) {
        let (at, disabled) =
            button(&self.out, name).unwrap_or_else(|| panic!("no button {name}: {:?}", testkit::texts(&self.out)));
        assert!(!disabled, "{name} is disabled");
        self.click_at(at);
    }

    /// The last button of that name (a confirmation window is drawn after the dialog under it).
    fn click_last(&mut self, name: &str) {
        let at = testkit::nodes(&self.out)
            .into_iter()
            .rfind(|(role, label, _, _)| {
                *role == egui::accesskit::Role::Button && label.as_deref().is_some_and(|l| l.trim() == name)
            })
            .unwrap_or_else(|| panic!("no button {name}"))
            .2
            .center();
        self.click_at(at);
    }

    fn click_at(&mut self, at: egui::Pos2) {
        for events in testkit::pointer_click(at) {
            self.run(events);
        }
        self.settle();
    }

    fn has(&self, text: &str) -> bool {
        has_text(&self.out, text)
    }

    fn wait(&mut self, what: &str, cond: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !cond(&self.app) {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
        self.settle();
    }

    fn open_panel(&mut self) {
        self.click(text::TFTP);
        assert!(self.app.tftp.open);
    }

    fn saved(&self) -> Settings {
        settings::load(&self.dir).settings
    }
}

impl Drop for T {
    fn drop(&mut self) {
        self.app.tftp.stop();
        self.app.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn plain() -> Vec<Adapter> {
    vec![adapter("7", "Ethernet 2", "dhcp", Some("10.0.0.5"), Some("10.0.0.1"))]
}

// ---------------------------------------------------------------- TFTP panel

#[test]
fn the_tftp_button_opens_the_panel_in_both_languages_and_widths() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for size in [WINDOW, MIN_WINDOW] {
            let mut t = T::new(size, &[("Ethernet", "192.168.1.100")], plain(), vec![]);
            assert!(!t.has(i18n::t("tftp.title")));
            t.open_panel();
            for key in [
                "tftp.title",
                "tftp.state_stopped",
                "tftp.folder",
                "tftp.port",
                "tftp.allow_upload",
                "tftp.addresses",
                "tftp.transfers",
                "tftp.files",
            ] {
                assert!(t.has(i18n::t(key)), "{lang:?} {size:?} {key}: {:?}", testkit::texts(&t.out));
            }
            for key in [
                "tftp.btn_start",
                "tftp.btn_change",
                "tftp.btn_adapters",
                "tftp.btn_copy",
                "tftp.btn_serverip",
                "tftp.btn_refresh",
            ] {
                assert!(button(&t.out, i18n::t(key)).is_some(), "{lang:?} {size:?} {key}");
            }
            // The address and the file of the folder.
            assert!(t.has("192.168.1.100") && t.has("fw.bin") && t.has("2.0 KB"));
            // No tab: the typing button says so.
            let (_, disabled) = button(&t.out, i18n::t("tftp.btn_serverip")).unwrap();
            assert!(disabled);
            // The button closes it again.
            t.click(text::TFTP);
            assert!(!t.app.tftp.open);
            assert!(!t.has(i18n::t("tftp.title")));
        }
    }
}

#[test]
fn the_panel_starts_and_stops_a_real_server_and_shows_a_transfer() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut t = T::new(WINDOW, &[("Ethernet", "192.168.1.100")], plain(), vec![]);
        t.open_panel();
        t.click(i18n::t("tftp.btn_start"));
        assert!(t.app.tftp.running(), "{:?}", t.app.tftp.error);
        let running = i18n::tf("tftp.state_running", &[("port", &t.port.to_string())]);
        assert!(t.has(&running), "{lang:?}: {:?}", testkit::texts(&t.out));
        assert!(button(&t.out, i18n::t("tftp.btn_stop")).is_some());
        // The port is locked while the server runs.
        assert!(t.has(i18n::t("tftp.waiting_running")));
        if lang == Lang::En {
            // The 0.3.2 words, ${loadaddr} included.
            assert!(t.has("Waiting for a device… e.g. U-Boot: tftpboot ${loadaddr} fw.bin"));
        }
        assert!(
            t.has(&i18n::tf("tftp.hint_linux", &[("port", &t.port.to_string())]))
                || t.has(i18n::t("tftp.hint_windows"))
        );
        // Fetch fw.bin the way U-Boot does.
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut rrq = vec![0u8, 1];
        rrq.extend_from_slice(b"fw.bin\0octet\0");
        client.send_to(&rrq, ("127.0.0.1", t.port)).unwrap();
        let mut got = 0;
        loop {
            let mut buf = [0u8; 600];
            let (n, from) = client.recv_from(&mut buf).unwrap();
            assert_eq!(buf[1], 3, "DATA");
            got += n - 4;
            client.send_to(&[0, 4, buf[2], buf[3]], from).unwrap();
            if n < 516 {
                break;
            }
        }
        assert_eq!(got, 2048);
        t.wait("the transfer to finish", |a| a.tftp.transfers.iter().any(|x| x.state == TransferState::Done));
        assert!(t.has(i18n::t("tftp.result_finished")), "{lang:?}: {:?}", testkit::texts(&t.out));
        assert!(t.has("127.0.0.1") && t.has(i18n::t("tftp.to_board")));
        // [Clear list] empties the finished ones.
        t.click(i18n::t("tftp.btn_clear"));
        assert!(t.app.tftp.transfers.is_empty());
        t.click(i18n::t("tftp.btn_stop"));
        assert!(!t.app.tftp.running());
        assert!(t.has(i18n::t("tftp.state_stopped")));
    }
}

#[test]
fn a_started_server_that_cannot_bind_says_why_and_a_bad_port_blocks_start() {
    let mut t = T::new(WINDOW, &[], vec![], vec![]);
    t.open_panel();
    // A bad port: [Start] is blocked, with the reason.
    t.app.tftp.set_port_text("0".into());
    t.settle();
    let (_, disabled) = button(&t.out, i18n::t("tftp.btn_start")).unwrap();
    assert!(disabled);
    assert!(t.has(i18n::t("tftp.err_port")));
    assert!(t.has(i18n::t("tftp.no_address")));
    // The port in use by someone else: the core's error shows and the state says "could not start".
    let taken = UdpSocket::bind("127.0.0.1:0").unwrap();
    t.app.tftp.set_port_text(taken.local_addr().unwrap().port().to_string());
    t.settle();
    t.click(i18n::t("tftp.btn_start"));
    assert!(!t.app.tftp.running());
    assert!(t.app.tftp.error.is_some());
    assert!(t.has(i18n::t("tftp.state_failed")));
}

#[test]
fn the_settings_go_to_settings_json() {
    let mut t = T::new(WINDOW, &[], vec![], vec![]);
    t.open_panel();
    t.app.tftp.set_port_text("6969".into());
    t.app.tftp.set_allow_upload(true);
    let other = t.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    t.app.tftp.set_folder(&other);
    let s = t.saved().tftp;
    assert_eq!((s.port, s.allow_upload, s.folder.as_str()), (6969, true, other.display().to_string().as_str()));
    // An uploaded-nothing folder is empty; the custom port shows the U-Boot hint.
    t.settle();
    assert!(t.has(&i18n::tf("tftp.port_uboot", &[("port", "6969")])));
    assert!(t.has(i18n::t("tftp.files_empty")));
}

#[test]
fn a_click_on_a_file_or_an_address_copies_it() {
    let mut t = T::new(WINDOW, &[("Ethernet", "192.168.1.100")], vec![], vec![]);
    t.open_panel();
    let copied = |t: &T| {
        t.out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(s) => Some(s.clone()),
            _ => None,
        })
    };
    // The file name is a button without a frame.
    let (at, _) = button(&t.out, "fw.bin").expect("the file");
    for events in testkit::pointer_click(at) {
        t.run(events);
        if let Some(c) = copied(&t) {
            assert_eq!(c, "fw.bin");
        }
    }
    assert!(t.app.tftp.is_copied("fw.bin"));
    t.settle();
    assert!(t.has(i18n::t("tftp.copied")));
    let (at, _) = button(&t.out, i18n::t("tftp.btn_copy")).unwrap();
    t.click_at(at);
    assert!(t.app.tftp.is_copied("192.168.1.100"));
}

#[test]
fn addresses_are_watched_and_a_lost_one_is_warned_about() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut t = T::new(WINDOW, &[("Ethernet", "192.168.1.100")], plain(), vec![]);
        t.open_panel();
        t.click(i18n::t("tftp.btn_start"));
        assert!(t.app.tftp.lost_addresses().is_empty());
        // The board rebooted: the PC's address went away and a link-local one came.
        *t.net.addresses.lock().unwrap() = vec![local("Ethernet", "169.254.7.7")];
        // Within 3 s nothing is looked at again...
        t.settle();
        assert!(t.has("192.168.1.100"), "{lang:?}: not polled before 3 s");
        // ...then the next look (forced here instead of waiting) sees it.
        let ctx = t.ctx.clone();
        t.app.tftp.tick(&ctx, true);
        t.settle();
        assert_eq!(t.app.tftp.lost_addresses(), vec!["192.168.1.100".to_string()]);
        let warn = i18n::tf("tftp.lost", &[("addresses", "192.168.1.100")]);
        assert!(t.has(&warn), "{lang:?}: {:?}", testkit::texts(&t.out));
        assert!(button(&t.out, i18n::t("tftp.btn_fixed")).is_some());
        // A link-local address: the typing button is "U-Boot → tab" and the row says "no DHCP".
        assert!(button(&t.out, i18n::t("tftp.btn_uboot")).is_some());
        assert!(t.has(i18n::t("tftp.no_dhcp")));
        // Stopped: no warning.
        t.click(i18n::t("tftp.btn_stop"));
        assert!(!t.has(&warn));
    }
}

#[test]
fn the_polling_interval_is_3_seconds() {
    assert_eq!(crate::tftp::POLL, Duration::from_secs(3));
}

#[test]
fn serverip_to_tab_types_the_command_into_the_connected_tab_without_enter() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut t = T::new(WINDOW, &[("Ethernet", "192.168.1.100")], vec![], vec![]);
    t.open_panel();
    let c = parse_quick_connect(&format!("raw 127.0.0.1:{}", listener.local_addr().unwrap().port())).unwrap();
    t.app.open_profile(profile_from_connection(new_id(), c, Some("Board")), None);
    t.wait("the tab to connect", |a| a.tabs[0].state.link() == LinkState::Connected);
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let (_, disabled) = button(&t.out, i18n::t("tftp.btn_serverip")).unwrap();
    assert!(!disabled);
    t.click(i18n::t("tftp.btn_serverip"));
    let mut got = Vec::new();
    let want = format!("setenv serverip 192.168.1.100; setenv tftpdstp {}", t.port).into_bytes();
    while got.len() < want.len() {
        let mut buf = [0u8; 64];
        let n = peer.read(&mut buf).unwrap();
        got.extend_from_slice(&buf[..n]);
    }
    assert_eq!(got, want.as_slice(), "typed like a paste, the user presses Enter");
}

#[test]
fn the_applied_reminder_names_the_adapter_and_offers_the_way_back() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let applied = vec![tw_model::netcfg::Applied {
            id: "7".into(),
            name: "Ethernet 2".into(),
            ip: "192.168.1.100".into(),
            prefix: 24,
            before: tw_model::netcfg::Saved {
                method: "dhcp".into(),
                addresses: vec![],
                gateway: None,
                connection: None,
                never_default: None,
                ignore_auto_dns: None,
                metric: None,
            },
        }];
        let mut t = T::new(
            WINDOW,
            &[("Ethernet 2", "192.168.1.100")],
            vec![adapter("7", "Ethernet 2", "manual", Some("192.168.1.100"), None)],
            applied,
        );
        t.open_panel();
        let text = i18n::tf("tftp.applied", &[("name", "Ethernet 2"), ("ip", "192.168.1.100"), ("prefix", "24")]);
        assert!(t.has(&text), "{lang:?}: {:?}", testkit::texts(&t.out));
        // "Back to DHCP…" opens the dialog on that adapter with its form open.
        let back = i18n::tf("tftp.btn_back", &[("what", crate::text::DHCP)]);
        t.click(&back);
        t.wait("the adapters", |a| a.netcfg.as_ref().is_some_and(|d| d.adapters.is_some()));
        assert_eq!(t.app.netcfg.as_ref().unwrap().editing.as_deref(), Some("7"));
        assert!(t.has(i18n::t("netcfg.title")));
    }
}

// ---------------------------------------------------------------- adapters dialog

fn open_dialog(t: &mut T) {
    t.open_panel();
    let name = crate::i18n::t("tftp.btn_adapters");
    t.click(name);
    t.wait("the adapters", |a| a.netcfg.as_ref().is_some_and(|d| d.adapters.is_some()));
}

#[test]
fn the_dialog_lists_adapters_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut t = T::new(WINDOW, &[], plain(), vec![]);
        open_dialog(&mut t);
        for key in ["netcfg.title", "netcfg.board_link", "netcfg.gateway"] {
            let want = if key == "netcfg.gateway" {
                i18n::tf(key, &[("gateways", "10.0.0.1")])
            } else {
                i18n::t(key).to_string()
            };
            assert!(t.has(&want), "{lang:?} {key}: {:?}", testkit::texts(&t.out));
        }
        assert!(t.has("Ethernet 2") && t.has("10.0.0.5/24") && t.has(crate::text::DHCP));
        assert!(button(&t.out, i18n::t("netcfg.btn_static")).is_some());
        assert!(button(&t.out, i18n::t("netcfg.btn_dhcp")).is_some());
        // Escape closes it.
        t.press_escape();
        assert!(t.app.netcfg.is_none());
    }
}

impl T {
    fn press_escape(&mut self) {
        for events in testkit::key(egui::Key::Escape, Modifiers::NONE) {
            self.run(events);
        }
        self.settle();
    }
}

#[test]
fn the_static_form_sizes_the_dialog_to_its_content_not_the_screen() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut t = T::new(WINDOW, &[], plain(), vec![]);
        open_dialog(&mut t);
        t.click(i18n::t("netcfg.btn_static"));
        assert!(t.has(i18n::t("netcfg.board_ip")));
        let tall: Vec<_> = testkit::nodes(&t.out)
            .into_iter()
            .filter(|(_, _, r, _)| (WINDOW.y * 0.7) < r.height() && r.width() > 500.0 && r.width() < 800.0)
            .collect();
        assert!(tall.is_empty(), "{lang:?}: the dialog is as tall as the screen: {tall:?}");
        let (at, _) = button(&t.out, i18n::t("netcfg.btn_apply")).expect("apply");
        // 0.9: the card is taller than the 0.4.0 window was (padding 16, 34 high fields, 30 high buttons).
        assert!(at.y < WINDOW.y * 0.9, "{lang:?}: apply at {at:?}");
    }
}

#[test]
fn a_static_address_is_applied_through_the_fake_and_remembered_with_the_way_back() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let before = vec![adapter("7", "Ethernet 2", "manual", Some("192.168.7.5"), None)];
        let mut t = T::new(WINDOW, &[], before, vec![]);
        open_dialog(&mut t);
        t.click(i18n::t("netcfg.btn_static"));
        assert!(t.has(i18n::t("netcfg.board_ip")));
        // The board's IP fills in the PC address (.100, or .101 when the board is .100).
        {
            let d = t.app.netcfg.as_mut().unwrap();
            d.form.board = "192.168.1.1".into();
            d.form.board_changed();
            assert_eq!((d.form.ip.as_str(), d.form.prefix), ("192.168.1.100", 24));
        }
        t.settle();
        assert!(t.has(&i18n::tf("netcfg.suggest", &[("ip", "192.168.1.100")])));
        t.click(i18n::t("netcfg.btn_apply"));
        t.wait("the change", |a| a.netcfg.as_ref().is_some_and(|d| d.busy.is_none() && d.done.is_some()));
        assert_eq!(t.net.calls.lock().unwrap().as_slice(), ["static 7 192.168.1.100/24 -"]);
        let done = i18n::tf(
            "netcfg.done_now",
            &[
                ("name", "Ethernet 2"),
                ("what", &i18n::tf("netcfg.what_static", &[("ip", "192.168.1.100"), ("prefix", "24")])),
                ("addresses", "192.168.1.100/24"),
            ],
        );
        assert!(t.has(&done), "{lang:?}: {:?}", testkit::texts(&t.out));
        // Remembered in settings.json, with the setting before.
        let applied = t.saved().netcfg.applied;
        assert_eq!(applied.len(), 1);
        assert_eq!(
            (applied[0].id.as_str(), applied[0].ip.as_str(), applied[0].before.method.as_str()),
            ("7", "192.168.1.100", "manual")
        );
        assert!(t.has(&i18n::tf("netcfg.mine", &[("before", &crate::netcfg::describe_saved(&applied[0].before))])));
        // [Restore previous] puts it back and forgets it.
        let what = i18n::t("tftp.back_previous");
        t.click(&i18n::tf("netcfg.btn_restore", &[("what", what)]));
        t.wait("the restore", |a| {
            a.netcfg.as_ref().is_some_and(|d| d.busy.is_none()) && a.settings.get(|s| s.netcfg.applied.is_empty())
        });
        assert_eq!(t.net.calls.lock().unwrap().last().map(String::as_str), Some("restore 7 manual"));
        assert!(t.saved().netcfg.applied.is_empty());
    }
}

#[test]
fn a_gateway_that_the_form_drops_asks_first_with_cancel_focused_and_cancel_changes_nothing() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut t = T::new(WINDOW, &[], plain(), vec![]);
        open_dialog(&mut t);
        t.click(i18n::t("netcfg.btn_static"));
        t.app.netcfg.as_mut().unwrap().form.ip = "192.168.1.100".into();
        t.settle();
        t.click(i18n::t("netcfg.btn_apply"));
        let text = i18n::tf("netcfg.confirm_gateway", &[("name", "Ethernet 2"), ("gateways", "10.0.0.1")]);
        assert!(t.has(&text), "{lang:?}: {:?}", testkit::texts(&t.out));
        assert!(t.net.calls.lock().unwrap().is_empty(), "nothing is changed before the answer");
        // Cancel is the button that Enter would press.
        let focused = t.ctx.memory(|m| m.focused());
        assert!(focused.is_some(), "a button has the focus");
        t.click_last(i18n::t("common.btn_cancel"));
        assert!(t.app.netcfg.as_ref().unwrap().confirm.is_none());
        assert!(t.net.calls.lock().unwrap().is_empty());
        // Again, and this time continue.
        t.click(i18n::t("netcfg.btn_apply"));
        t.click_last(i18n::t("netcfg.btn_continue"));
        let net = t.net.clone();
        t.wait("the call", move |_| !net.calls.lock().unwrap().is_empty());
        assert_eq!(t.net.calls.lock().unwrap().as_slice(), ["static 7 192.168.1.100/24 -"]);
    }
}

#[test]
fn dhcp_asks_when_it_is_the_only_uplink_unless_board_link_is_off() {
    let mut t = T::new(WINDOW, &[], plain(), vec![]);
    open_dialog(&mut t);
    // "Board link: no internet route" is on by default: the only way out would go.
    t.click(i18n::t("netcfg.btn_dhcp"));
    assert!(t.has(&i18n::tf("netcfg.confirm_uplink", &[("name", "Ethernet 2")])));
    t.click_last(i18n::t("netcfg.btn_continue"));
    let net = t.net.clone();
    t.wait("the call", move |_| !net.calls.lock().unwrap().is_empty());
    assert_eq!(t.net.calls.lock().unwrap().as_slice(), ["dhcp 7 board"]);
    // Unticked: no question, plain DHCP.
    t.wait("idle", |a| a.netcfg.as_ref().is_some_and(|d| d.busy.is_none()));
    *t.net.adapters.lock().unwrap() = plain();
    t.app.netcfg.as_mut().unwrap().no_route.insert("7".into(), false);
    t.app.netcfg.as_mut().unwrap().adapters = Some(plain());
    t.settle();
    t.click(i18n::t("netcfg.btn_dhcp"));
    let net = t.net.clone();
    t.wait("the second call", move |_| net.calls.lock().unwrap().len() == 2);
    assert_eq!(t.net.calls.lock().unwrap()[1], "dhcp 7 normal");
}

#[test]
fn a_failed_change_shows_the_reason_and_forgets_nothing() {
    let mut t = T::new(WINDOW, &[], vec![adapter("7", "Ethernet 2", "dhcp", None, None)], vec![]);
    *t.net.fail.lock().unwrap() = Some("The user declined".into());
    open_dialog(&mut t);
    t.click(i18n::t("netcfg.btn_static"));
    t.app.netcfg.as_mut().unwrap().form.ip = "192.168.1.100".into();
    t.settle();
    t.click(i18n::t("netcfg.btn_apply"));
    t.wait("the answer", |a| a.netcfg.as_ref().is_some_and(|d| d.error.is_some()));
    assert!(t.has("Ethernet 2: The user declined"));
    assert!(t.saved().netcfg.applied.is_empty());
}

#[test]
fn adapters_that_are_no_longer_static_are_pruned_from_the_remembered_list() {
    let applied = vec![tw_model::netcfg::Applied {
        id: "7".into(),
        name: "Ethernet 2".into(),
        ip: "192.168.1.100".into(),
        prefix: 24,
        before: tw_model::netcfg::Saved {
            method: "dhcp".into(),
            addresses: vec![],
            gateway: None,
            connection: None,
            never_default: None,
            ignore_auto_dns: None,
            metric: None,
        },
    }];
    // The adapter is on DHCP again (changed outside the app).
    let mut t = T::new(WINDOW, &[], plain(), applied);
    assert_eq!(t.saved().netcfg.applied.len(), 1);
    open_dialog(&mut t);
    assert!(t.saved().netcfg.applied.is_empty());
}

#[test]
fn the_form_checks_the_address_before_anything_is_asked_of_the_system() {
    use crate::netcfg::{form_error, StaticForm};
    let f =
        |ip: &str, prefix: u8, gw: &str| StaticForm { board: String::new(), ip: ip.into(), prefix, gateway: gw.into() };
    assert_eq!(form_error(&f("192.168.1.100", 24, "")), None);
    assert_eq!(form_error(&f("192.168.1.100", 24, "192.168.1.1")), None);
    assert_eq!(form_error(&f("nope", 24, "")), Some("netcfg.err_ip"));
    assert_eq!(form_error(&f("192.168.1.100", 31, "")), Some("netcfg.err_prefix"));
    assert_eq!(form_error(&f("127.0.0.1", 24, "")), Some("netcfg.err_ip_unusable"));
    assert_eq!(form_error(&f("192.168.1.0", 24, "")), Some("netcfg.err_ip_network"));
    assert_eq!(form_error(&f("192.168.1.255", 24, "")), Some("netcfg.err_ip_network"));
    assert_eq!(form_error(&f("192.168.1.100", 24, "x")), Some("netcfg.err_gateway"));
    assert_eq!(form_error(&f("192.168.1.100", 24, "10.0.0.1")), Some("netcfg.err_gateway_subnet"));
    // Every key it can return is in the dictionary of both languages.
    for key in [
        "netcfg.err_ip",
        "netcfg.err_prefix",
        "netcfg.err_ip_unusable",
        "netcfg.err_ip_network",
        "netcfg.err_gateway",
        "netcfg.err_gateway_subnet",
    ] {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            assert_ne!(i18n::t(key), key);
        }
    }
}

#[test]
fn the_board_ip_suggests_the_pc_address() {
    use crate::netcfg::StaticForm;
    let mut f = StaticForm { board: "192.168.1.1".into(), ip: String::new(), prefix: 16, gateway: String::new() };
    f.board_changed();
    assert_eq!((f.ip.as_str(), f.prefix), ("192.168.1.100", 24));
    f.board = "192.168.1.100".into();
    f.board_changed();
    assert_eq!(f.ip, "192.168.1.101");
    f.board = "192.168.1".into();
    f.ip = "keep".into();
    f.board_changed();
    assert_eq!(f.ip, "keep");
    assert_eq!(f.suggestion(), None);
}

/// Korean words from their code points (the source keeps no Hangul outside the dictionary).
fn ko(points: &[u32]) -> String {
    points.iter().map(|p| char::from_u32(*p).unwrap()).collect()
}

#[test]
fn the_netcfg_and_tftp_words_follow_the_glossary() {
    let _l = i18n::test_lang(Lang::Ko);
    // Start / Stop (G-47), Apply (G-64), finished (G-22); "complete" (G-22: not this word) is not used.
    assert_eq!(i18n::t("tftp.btn_start"), ko(&[0xC2DC, 0xC791]));
    assert_eq!(i18n::t("tftp.btn_stop"), ko(&[0xC911, 0xC9C0]));
    assert_eq!(i18n::t("netcfg.btn_apply"), ko(&[0xC801, 0xC6A9]));
    assert_eq!(i18n::t("tftp.result_finished"), ko(&[0xB05D, 0xB0A8]));
    assert!(!i18n::t("tftp.result_finished").contains(&ko(&[0xC644, 0xB8CC])));
}

/// Latin words that may stay on a Korean screen: product, protocol and unit names, and what the user typed.
const KO_SCREEN_ALLOWED: &[&str] = &["TFTP", "ZZ", "ms", "IP"];

fn english_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()) && !KO_SCREEN_ALLOWED.contains(w))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_korean_tftp_error_shows_no_english_words() {
    let _l = i18n::test_lang(Lang::Ko);
    let mut t = T::new(vec2(1100.0, 800.0), &[("Ethernet", "10.0.0.5")], plain(), Vec::new());
    t.open_panel();
    t.app.tftp.folder = t.dir.join("missing").display().to_string();
    t.app.tftp.start();
    t.settle();
    let shown = t.app.tftp.error.clone().expect("the server cannot start without its folder");
    assert!(t.has(&shown), "{shown}: {:?}", testkit::texts(&t.out));
    let prefix = shown.split(':').next().unwrap();
    assert!(english_words(prefix).is_empty(), "{shown}");
    // The rest of the line is the folder the user chose.
    let want = i18n::msg(&tw_core::Msg::new("msg.tftp_folder_missing").with("path", ""));
    assert!(shown.contains(want.split(":").next().unwrap()), "{shown}");
}

/// The .deb gives cap_net_bind_service to the port 69 helper only, never to the main program (a
/// program with a file capability is not dumpable, and the desktop portal's file dialogs then fail),
/// clears one left by 0.3.x, and ships the helper where tw-bind69 looks for it.
#[test]
fn the_deb_grants_port_69_to_the_helper_only() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let postinst = std::fs::read_to_string(root.join("packaging/linux/deb-scripts/postinst")).unwrap();
    let grants: Vec<&str> = postinst.lines().map(str::trim).filter(|l| l.contains("=+ep")).collect();
    assert_eq!(grants.len(), 1, "{grants:?}");
    assert!(
        grants[0].starts_with("setcap cap_net_bind_service=+ep /usr/lib/TermWorker/termworker-bind69"),
        "{grants:?}"
    );
    assert!(!postinst.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("=+ep /usr/bin/")), "{postinst}");
    assert!(postinst.contains("setcap -r /usr/bin/termworker"), "a capability from 0.3.x is cleared");
    let manifest = std::fs::read_to_string(root.join("crates/tw-app/Cargo.toml")).unwrap();
    assert!(
        manifest.contains(r#"["target/release/termworker-bind69", "usr/lib/TermWorker/", "755"]"#),
        "the deb ships the helper"
    );
    // Where the TFTP server looks for it.
    assert_eq!(tw_bind69::HELPER, "/usr/lib/TermWorker/termworker-bind69");
}
