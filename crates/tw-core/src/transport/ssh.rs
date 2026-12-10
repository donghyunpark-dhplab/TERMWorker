//! SSH transport (pure Rust, via `russh`).
//!
//! * Host keys are verified against TermWorker's own `known_hosts` file
//!   (OpenSSH format). Unknown keys are shown to the user with their SHA-256
//!   fingerprint; changed keys are refused outright.
//! * Authentication: password (falling back to keyboard-interactive, which many
//!   servers use for passwords) or a private key file with optional passphrase.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use russh::client::{self, KeyboardInteractiveAuthResponse};
use russh::kex;
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{cipher, mac, Preferred};
use russh::{ChannelMsg, Disconnect};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};

use super::{
    connect_failed, EventSink, HostKeyDecision, HostKeyPrompt, HostKeySlot, LinkState, SpawnContext, TransportCmd,
    TransportEvent,
};
use crate::config::{SshAuth, SshConfig};
use crate::msg::{self, Msg};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(15);
const TERM: &str = "xterm-256color";

/// The algorithm lists offered to the board. `legacy` adds what old boards (Dropbear 2012 and the
/// like) need: SHA-1 key exchange, AES-CBC and HMAC-SHA1. No 3DES, no DSS.
pub(crate) fn preferred(legacy: bool) -> Preferred {
    let mut p = Preferred::DEFAULT;
    if legacy {
        let mut kex = p.kex.to_vec();
        // Before the "ext-info"/strict-kex markers at the end of the list.
        let at = kex.iter().position(|k| *k == kex::EXTENSION_SUPPORT_AS_CLIENT).unwrap_or(kex.len());
        kex.splice(at..at, [kex::DH_G14_SHA1, kex::DH_G1_SHA1]);
        p.kex = kex.into();
        let mut ciphers = p.cipher.to_vec();
        ciphers.extend([cipher::AES_128_CBC, cipher::AES_192_CBC, cipher::AES_256_CBC]);
        p.cipher = ciphers.into();
        let mut macs = p.mac.to_vec();
        macs.extend([mac::HMAC_SHA1_ETM, mac::HMAC_SHA1]);
        p.mac = macs.into();
    }
    p
}

struct Handler {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    sink: EventSink,
    slot: HostKeySlot,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(&mut self, server_key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key: PublicKey = match server_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(cert) => PublicKey::from(cert.public_key().clone()),
        };

        match keys::check_known_hosts_path(&self.host, self.port, &key, &self.known_hosts) {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(keys::Error::KeyChanged { line }) => {
                self.sink.notice(
                    Msg::new("msg.ssh_host_key_changed")
                        .with("host", self.host.as_str())
                        .with_str("port", self.port)
                        .with_str("line", line)
                        .with("file", self.known_hosts.display().to_string()),
                );
                return Ok(false);
            }
            // Missing or unreadable file: treat the host as unknown.
            Err(_) => {}
        }

        let (tx, rx) = oneshot::channel();
        *self.slot.lock().unwrap() = Some(tx);
        self.sink.send(TransportEvent::HostKey(HostKeyPrompt {
            host: self.host.clone(),
            port: self.port,
            algorithm: key.algorithm().as_str().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        }));

        match rx.await {
            Ok(HostKeyDecision::AcceptAndSave) => {
                if let Err(e) =
                    keys::known_hosts::learn_known_hosts_path(&self.host, self.port, &key, &self.known_hosts)
                {
                    self.sink.notice(Msg::new("msg.ssh_host_key_save_failed").with("reason", Msg::text(e.to_string())));
                }
                Ok(true)
            }
            Ok(HostKeyDecision::AcceptOnce) => Ok(true),
            Ok(HostKeyDecision::Reject) | Err(_) => Ok(false),
        }
    }

    async fn auth_banner(&mut self, banner: &str, _session: &mut client::Session) -> Result<(), Self::Error> {
        let text = banner.replace("\r\n", "\n").replace('\n', "\r\n");
        self.sink.data(text.into_bytes());
        Ok(())
    }
}

pub async fn run(cfg: SshConfig, ctx: SpawnContext, cmd_rx: mpsc::UnboundedReceiver<TransportCmd>, sink: EventSink) {
    let SpawnContext { cols, rows, known_hosts, hostkey_slot, secret } = ctx;
    sink.state(
        LinkState::Connecting,
        Msg::new("msg.connecting").with("target", format!("{}@{}:{}", cfg.username, cfg.host, cfg.port)),
    );

    let handle = match connect(&cfg, known_hosts, hostkey_slot, secret, &sink).await {
        Ok(h) => h,
        Err(msg) => {
            sink.state(LinkState::Disconnected, msg);
            return;
        }
    };

    if let Some(reason) = shell(&handle, &cfg, cols, rows, cmd_rx, &sink).await {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        sink.state(LinkState::Disconnected, reason);
    } else {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
    }
}

async fn connect(
    cfg: &SshConfig,
    known_hosts: PathBuf,
    slot: HostKeySlot,
    secret: Option<String>,
    sink: &EventSink,
) -> Result<client::Handle<Handler>, Msg> {
    let target = format!("{}:{}", cfg.host, cfg.port);
    let stream = match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((cfg.host.as_str(), cfg.port))).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(connect_failed(&target, msg::io_error(&e))),
        Err(_) => return Err(connect_failed(&target, Msg::new("msg.timed_out"))),
    };
    let _ = stream.set_nodelay(true);

    let config = Arc::new(client::Config {
        keepalive_interval: (cfg.keepalive_secs > 0).then(|| Duration::from_secs(cfg.keepalive_secs as u64)),
        keepalive_max: 3,
        inactivity_timeout: None,
        nodelay: true,
        preferred: preferred(cfg.legacy_algorithms),
        ..Default::default()
    });
    let handler = Handler { host: cfg.host.clone(), port: cfg.port, known_hosts, sink: sink.clone(), slot };

    let mut handle = client::connect_stream(config, stream, handler).await.map_err(|e| match e {
        russh::Error::UnknownKey => Msg::new("msg.ssh_host_key_refused"),
        russh::Error::NoCommonAlgo { kind, .. } if !cfg.legacy_algorithms => Msg::new("msg.ssh_no_common_algo")
            .with("target", target.as_str())
            .with("kind", Msg::new(algorithm_kind_id(&kind))),
        other => Msg::new("msg.ssh_handshake_failed")
            .with("target", target.as_str())
            .with("reason", Msg::text(other.to_string())),
    })?;

    let user = cfg.username.clone();
    let authenticated = match cfg.auth {
        SshAuth::PublicKey => {
            let path = cfg
                .key_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .ok_or_else(|| Msg::new("msg.ssh_no_key_file"))?;
            let passphrase = secret.as_deref().filter(|s| !s.is_empty());
            let key = match keys::load_secret_key(path, passphrase) {
                Ok(k) => k,
                Err(keys::Error::KeyIsEncrypted) => {
                    sink.send(TransportEvent::AuthFailed);
                    return Err(Msg::new("msg.ssh_key_encrypted"));
                }
                Err(e) => {
                    return Err(Msg::new("msg.ssh_key_load_failed")
                        .with("path", path)
                        .with("reason", Msg::text(e.to_string())))
                }
            };
            let hash = handle.best_supported_rsa_hash().await.map_err(lib_err)?.flatten();
            handle
                .authenticate_publickey(&user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(lib_err)?
                .success()
        }
        SshAuth::Password => {
            let password = secret.unwrap_or_default();
            let ok = handle.authenticate_password(&user, &password).await.map_err(lib_err)?.success();
            ok || keyboard_interactive(&mut handle, &user, &password).await?
        }
    };

    if !authenticated {
        sink.send(TransportEvent::AuthFailed);
        return Err(Msg::new("msg.ssh_auth_failed").with("user", user.as_str()).with("host", cfg.host.as_str()));
    }
    Ok(handle)
}

/// An error text of the SSH library, shown as it is.
fn lib_err(e: impl std::fmt::Display) -> Msg {
    Msg::text(e.to_string())
}

/// Answer keyboard-interactive prompts with the password (covers PAM-based password logins).
async fn keyboard_interactive(handle: &mut client::Handle<Handler>, user: &str, password: &str) -> Result<bool, Msg> {
    let mut resp = handle.authenticate_keyboard_interactive_start(user, None::<String>).await.map_err(lib_err)?;
    for _ in 0..5 {
        match resp {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers =
                    prompts.iter().map(|p| if p.echo { String::new() } else { password.to_string() }).collect();
                resp = handle.authenticate_keyboard_interactive_respond(answers).await.map_err(lib_err)?;
            }
        }
    }
    Ok(false)
}

/// Run an interactive shell. Returns the disconnect reason, or `None` if the user closed the session.
async fn shell(
    handle: &client::Handle<Handler>,
    cfg: &SshConfig,
    cols: u16,
    rows: u16,
    mut cmd_rx: mpsc::UnboundedReceiver<TransportCmd>,
    sink: &EventSink,
) -> Option<Msg> {
    let channel = match handle.channel_open_session().await {
        Ok(c) => c,
        Err(e) => return Some(Msg::new("msg.ssh_channel_failed").with("reason", lib_err(e))),
    };
    if let Err(e) = channel.request_pty(false, TERM, cols as u32, rows as u32, 0, 0, &[]).await {
        return Some(Msg::new("msg.ssh_pty_failed").with("reason", lib_err(e)));
    }
    if let Err(e) = channel.request_shell(false).await {
        return Some(Msg::new("msg.ssh_shell_failed").with("reason", lib_err(e)));
    }
    sink.state(LinkState::Connected, Msg::text(format!("{}@{}:{}", cfg.username, cfg.host, cfg.port)));

    let (mut rd, wr) = channel.split();
    let mut exit_status: Option<u32> = None;
    loop {
        tokio::select! {
            msg = rd.wait() => match msg {
                Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                    if !sink.data(data.to_vec()) {
                        return None;
                    }
                }
                Some(ChannelMsg::ExitStatus { exit_status: code }) => exit_status = Some(code),
                Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
            cmd = cmd_rx.recv() => match cmd {
                None | Some(TransportCmd::Close) => return None,
                Some(TransportCmd::Write(data) | TransportCmd::WriteData(data)) => {
                    if let Err(e) = wr.data_bytes(data).await {
                        return Some(Msg::new("msg.connection_lost").with("reason", lib_err(e)));
                    }
                }
                Some(TransportCmd::Resize { cols, rows }) => {
                    let _ = wr.window_change(cols as u32, rows as u32, 0, 0).await;
                }
                Some(TransportCmd::Sync(done)) => {
                    let _ = done.send(());
                }
                Some(TransportCmd::OpenChannel(reply)) => {
                    let opened = match tokio::time::timeout(CHANNEL_TIMEOUT, handle.channel_open_session()).await {
                        Ok(Ok(c)) => Ok(c),
                        Ok(Err(e)) => Err(Msg::new("msg.ssh_channel_failed").with("reason", lib_err(e))),
                        Err(_) => Err(Msg::new("msg.ssh_channel_failed").with("reason", Msg::new("msg.timed_out"))),
                    };
                    let _ = reply.send(opened);
                }
                Some(_) => {}
            }
        }
    }
    Some(match exit_status {
        Some(code) => Msg::new("msg.ssh_shell_exited").with_str("code", code),
        None => Msg::new("msg.closed_by_remote"),
    })
}

/// The dictionary word of the kind of algorithm the two sides have none in common.
fn algorithm_kind_id(kind: &russh::AlgorithmKind) -> &'static str {
    match kind {
        russh::AlgorithmKind::Kex => "msg.ssh_kind_kex",
        russh::AlgorithmKind::Key => "msg.ssh_kind_host_key",
        russh::AlgorithmKind::Cipher => "msg.ssh_kind_cipher",
        russh::AlgorithmKind::Compression => "msg.ssh_kind_compression",
        russh::AlgorithmKind::Mac => "msg.ssh_kind_mac",
    }
}

#[cfg(test)]
#[path = "ssh_tests.rs"]
mod tests;
