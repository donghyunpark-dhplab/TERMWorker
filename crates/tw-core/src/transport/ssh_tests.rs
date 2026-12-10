//! End-to-end tests of the SSH transport against an in-process russh server.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;

use super::{preferred, run};
use crate::config::{SshAuth, SshConfig};
use crate::transport::ssh_testserver::{start_board, start_server};
use crate::transport::{
    EventSink, HostKeyDecision, HostKeySlot, LinkState, SpawnContext, TransportCmd, TransportEvent,
};

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name).display().to_string()
}

struct Client {
    cmd: mpsc::UnboundedSender<TransportCmd>,
    events: mpsc::UnboundedReceiver<TransportEvent>,
    slot: HostKeySlot,
}

fn connect(
    port: u16,
    user: &str,
    auth: SshAuth,
    key: Option<String>,
    secret: Option<&str>,
    known_hosts: &Path,
) -> Client {
    let (cmd, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, events) = mpsc::unbounded_channel();
    let slot: HostKeySlot = Arc::new(Mutex::new(None));
    let cfg = SshConfig {
        host: "127.0.0.1".into(),
        port,
        username: user.into(),
        auth,
        key_path: key,
        keepalive_secs: 0,
        legacy_algorithms: false,
    };
    let ctx = SpawnContext {
        cols: 80,
        rows: 24,
        known_hosts: known_hosts.to_path_buf(),
        hostkey_slot: slot.clone(),
        secret: secret.map(str::to_string),
    };
    tokio::spawn(run(cfg, ctx, cmd_rx, EventSink::new(ev_tx)));
    Client { cmd, events, slot }
}

impl Client {
    async fn next(&mut self) -> TransportEvent {
        tokio::time::timeout(Duration::from_secs(10), self.events.recv())
            .await
            .expect("timed out waiting for an event")
            .expect("transport ended")
    }

    /// Wait for an event matching `pred`, answering host-key prompts with `decision`.
    async fn until(
        &mut self,
        decision: HostKeyDecision,
        pred: impl Fn(&TransportEvent) -> bool,
    ) -> (TransportEvent, bool) {
        let mut prompted = false;
        loop {
            let ev = self.next().await;
            if let TransportEvent::HostKey(_) = ev {
                prompted = true;
                let tx = self.slot.lock().unwrap().take().expect("prompt without slot");
                tx.send(decision).unwrap();
                continue;
            }
            if pred(&ev) {
                return (ev, prompted);
            }
        }
    }

    async fn until_data(&mut self, needle: &str) {
        let mut seen = String::new();
        loop {
            if let TransportEvent::Data(d) = self.next().await {
                seen.push_str(&String::from_utf8_lossy(&d));
                if seen.contains(needle) {
                    return;
                }
            }
        }
    }
}

fn is_state(ev: &TransportEvent, want: LinkState) -> bool {
    matches!(ev, TransportEvent::State { state, .. } if *state == want)
}

fn temp_known_hosts(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("termworker-kh-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

#[tokio::test]
async fn password_login_shell_io_resize_and_trust_on_first_use() {
    let port = start_server().await;
    let kh = temp_known_hosts("tofu");

    let mut c = connect(port, "tester", SshAuth::Password, None, Some("pw"), &kh);
    let (_, prompted) = c.until(HostKeyDecision::AcceptAndSave, |e| is_state(e, LinkState::Connected)).await;
    assert!(prompted, "first connection must ask about the unknown host key");
    c.until_data("WELCOME").await;

    c.cmd.send(TransportCmd::Write(b"hi".to_vec())).unwrap();
    c.until_data("echo:hi").await;
    c.cmd.send(TransportCmd::Resize { cols: 132, rows: 43 }).unwrap();
    c.until_data("resized:132x43").await;
    c.cmd.send(TransportCmd::Close).unwrap();

    // Second connection: key is now known, so no prompt.
    let mut c2 = connect(port, "tester", SshAuth::Password, None, Some("pw"), &kh);
    let (_, prompted) = c2.until(HostKeyDecision::Reject, |e| is_state(e, LinkState::Connected)).await;
    assert!(!prompted, "known host must not prompt again");
    let _ = std::fs::remove_file(&kh);
}

#[tokio::test]
async fn wrong_password_reports_auth_failure() {
    let port = start_server().await;
    let kh = temp_known_hosts("badpw");
    let mut c = connect(port, "tester", SshAuth::Password, None, Some("nope"), &kh);
    c.until(HostKeyDecision::AcceptOnce, |e| matches!(e, TransportEvent::AuthFailed)).await;
    c.until(HostKeyDecision::Reject, |e| is_state(e, LinkState::Disconnected)).await;
}

#[tokio::test]
async fn rejecting_host_key_aborts() {
    let port = start_server().await;
    let kh = temp_known_hosts("reject");
    let mut c = connect(port, "tester", SshAuth::Password, None, Some("pw"), &kh);
    let (ev, prompted) = c.until(HostKeyDecision::Reject, |e| is_state(e, LinkState::Disconnected)).await;
    assert!(prompted);
    match ev {
        TransportEvent::State { message: Some(m), .. } => assert!(m.english().contains("not accepted"), "{m}"),
        other => panic!("unexpected {other:?}"),
    }
    assert!(!kh.exists(), "rejected key must not be saved");
}

#[tokio::test]
async fn encrypted_private_key_needs_passphrase() {
    let port = start_server().await;
    let kh = temp_known_hosts("key");
    let key = fixture("test_user_ed25519_encrypted");

    let mut c = connect(port, "keyuser", SshAuth::PublicKey, Some(key.clone()), None, &kh);
    c.until(HostKeyDecision::AcceptOnce, |e| matches!(e, TransportEvent::AuthFailed)).await;

    let mut c = connect(port, "keyuser", SshAuth::PublicKey, Some(key), Some("secret-pass"), &kh);
    c.until(HostKeyDecision::AcceptOnce, |e| is_state(e, LinkState::Connected)).await;
    c.until_data("WELCOME").await;
}

#[tokio::test]
async fn changed_host_key_is_refused_without_prompt() {
    let port = start_server().await;
    let kh = temp_known_hosts("changed");
    // Record a different ed25519 key for this host:port.
    std::fs::write(
        &kh,
        format!(
            "[127.0.0.1]:{port} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMYLaCfo3vCprAGC2cetvcF3Ae7xmiM0biLr4Uj4+CJv\n"
        ),
    )
    .unwrap();
    let mut c = connect(port, "tester", SshAuth::Password, None, Some("pw"), &kh);
    let (mut warned, mut prompted) = (false, false);
    loop {
        match c.next().await {
            TransportEvent::Notice(n) if n.english().contains("CHANGED") => warned = true,
            TransportEvent::HostKey(_) => prompted = true,
            TransportEvent::State { state: LinkState::Disconnected, .. } => break,
            _ => {}
        }
    }
    assert!(warned, "user must be warned about the changed key");
    assert!(!prompted, "a changed key must never be offered for acceptance");
    assert_eq!(std::fs::read_to_string(&kh).unwrap().lines().count(), 1, "known_hosts must be untouched");
    let _ = std::fs::remove_file(&kh);
}

#[test]
fn legacy_flag_adds_only_the_old_algorithms() {
    let (new, old) = (preferred(false), preferred(true));
    let has = |p: &russh::Preferred, name: &str| {
        p.kex.iter().any(|k| k.as_ref() == name)
            || p.cipher.iter().any(|c| c.as_ref() == name)
            || p.mac.iter().any(|m| m.as_ref() == name)
    };
    for name in [
        "diffie-hellman-group14-sha1",
        "diffie-hellman-group1-sha1",
        "aes128-cbc",
        "aes192-cbc",
        "aes256-cbc",
        "hmac-sha1",
        "hmac-sha1-etm@openssh.com",
    ] {
        assert!(!has(&new, name), "{name} must be off by default");
        assert!(has(&old, name), "{name} missing with the flag");
    }
    for name in ["3des-cbc", "ssh-dss"] {
        assert!(!has(&old, name), "{name} must never be offered");
    }
    // The default lists are all still there, in front.
    assert_eq!(old.cipher[..new.cipher.len()], new.cipher[..]);
    assert_eq!(old.mac[..new.mac.len()], new.mac[..]);
}

/// A board that only speaks the old algorithms.
fn old_board_lists() -> russh::Preferred {
    use russh::{cipher, kex, mac};
    let mut p = russh::Preferred::DEFAULT;
    p.kex = vec![kex::DH_G14_SHA1].into();
    p.cipher = vec![cipher::AES_128_CBC].into();
    p.mac = vec![mac::HMAC_SHA1].into();
    p
}

#[tokio::test]
async fn an_old_board_needs_the_legacy_flag_and_the_error_says_so() {
    let (port, _) = start_board(Some(old_board_lists())).await;
    let kh = temp_known_hosts("legacy");

    let mut c = connect(port, "tester", SshAuth::Password, None, Some("pw"), &kh);
    let (ev, _) = c.until(HostKeyDecision::AcceptOnce, |e| is_state(e, LinkState::Disconnected)).await;
    match ev {
        TransportEvent::State { message: Some(m), .. } => {
            let text = m.english();
            assert!(text.contains("Old device compatibility (old SSH algorithms)"), "{text}");
        }
        other => panic!("unexpected {other:?}"),
    }

    let mut c = connect_legacy(port, &kh);
    c.until(HostKeyDecision::AcceptOnce, |e| is_state(e, LinkState::Connected)).await;
    c.until_data("WELCOME").await;
    let _ = std::fs::remove_file(&kh);
}

fn connect_legacy(port: u16, known_hosts: &Path) -> Client {
    let (cmd, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, events) = mpsc::unbounded_channel();
    let slot: HostKeySlot = Arc::new(Mutex::new(None));
    let cfg = SshConfig {
        host: "127.0.0.1".into(),
        port,
        username: "tester".into(),
        auth: SshAuth::Password,
        key_path: None,
        keepalive_secs: 0,
        legacy_algorithms: true,
    };
    let ctx = SpawnContext {
        cols: 80,
        rows: 24,
        known_hosts: known_hosts.to_path_buf(),
        hostkey_slot: slot.clone(),
        secret: Some("pw".into()),
    };
    tokio::spawn(run(cfg, ctx, cmd_rx, EventSink::new(ev_tx)));
    Client { cmd, events, slot }
}
