//! An in-process russh server that plays a board: a shell that echoes, exec commands with scripted
//! results, and an `scp -t` sink that records what it receives. Used by the SSH, upload and script tests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::server::{self, Auth, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Preferred};
use tokio::net::TcpListener;

pub(crate) const HOST_KEY: &str = include_str!("../../tests/fixtures/test_host_ed25519");

/// What the board saw, and switches for how it behaves.
#[derive(Default)]
pub(crate) struct Board {
    /// Every exec command, in order.
    pub commands: Mutex<Vec<String>>,
    /// Files received by `scp -t`: (directory, name, content).
    pub files: Mutex<Vec<(String, String, Vec<u8>)>>,
    /// No scp on the board: exit 127 and "scp: not found" on stderr.
    pub scp_missing: AtomicBool,
    /// scp finishes without an exit status.
    pub scp_no_status: AtomicBool,
    /// Channels the client closed (exec channels included).
    pub closed: AtomicUsize,
    /// Signals the client sent to a channel (by name, e.g. "TERM").
    pub signals: Mutex<Vec<String>>,
}

impl Board {
    pub fn commands(&self) -> Vec<String> {
        self.commands.lock().unwrap().clone()
    }
}

enum Scp {
    Header(Vec<u8>),
    Body { name: String, left: u64, data: Vec<u8> },
    Trailer { name: String, data: Vec<u8> },
    Done,
}

#[derive(Clone)]
struct TestServer {
    board: Arc<Board>,
    scp: Arc<Mutex<HashMap<ChannelId, (String, Scp)>>>,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(s).replace("'\\''", "'")
}

impl server::Handler for TestServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == "tester" && password == "pw" { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(&mut self, user: &str, _key: VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        Ok(if user == "keyuser" { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        session.data(channel, b"WELCOME\r\n".to_vec())?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let cmd = String::from_utf8_lossy(data).to_string();
        self.board.commands.lock().unwrap().push(cmd.clone());
        session.channel_success(channel)?;
        if let Some(dir) = cmd.strip_prefix("scp -t ") {
            if self.board.scp_missing.load(Ordering::SeqCst) {
                session.extended_data(channel, 1, b"sh: scp: not found\n".to_vec())?;
                session.exit_status_request(channel, 127)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else {
                self.scp.lock().unwrap().insert(channel, (unquote(dir), Scp::Header(Vec::new())));
                session.data(channel, vec![0])?;
            }
            return Ok(());
        }
        match cmd.as_str() {
            "slow" => {} // never answers
            "nostatus" => {
                session.data(channel, b"partial\n".to_vec())?;
                session.eof(channel)?;
                session.close(channel)?;
            }
            c if c.starts_with("fail") => {
                let code: u32 = c[4..].split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(1);
                session.extended_data(channel, 1, b"boom\n".to_vec())?;
                session.exit_status_request(channel, code)?;
                session.eof(channel)?;
                session.close(channel)?;
            }
            c => {
                session.data(channel, format!("ran:{c}\n").into_bytes())?;
                session.extended_data(channel, 1, format!("err:{c}\n").into_bytes())?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            }
        }
        Ok(())
    }

    async fn data(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        let mut scps = self.scp.lock().unwrap();
        let Some((dir, state)) = scps.get_mut(&channel) else {
            drop(scps);
            let reply = format!("echo:{}", String::from_utf8_lossy(data));
            session.data(channel, reply.into_bytes())?;
            return Ok(());
        };
        let mut input = data;
        while !input.is_empty() {
            match state {
                Scp::Header(line) => {
                    let end = input.iter().position(|b| *b == b'\n');
                    line.extend_from_slice(&input[..end.unwrap_or(input.len())]);
                    input = &input[end.map_or(input.len(), |e| e + 1)..];
                    if end.is_none() {
                        break;
                    }
                    let text = String::from_utf8_lossy(line).to_string();
                    let mut parts = text.splitn(3, ' ');
                    let (mode, size, name) = (parts.next(), parts.next(), parts.next());
                    assert_eq!(mode, Some("C0644"), "{text}");
                    if dir.starts_with("/nonexistent") {
                        session.data(
                            channel,
                            format!("\u{1}scp: {dir}/{}: No such file or directory\n", name.unwrap()).into_bytes(),
                        )?;
                        *state = Scp::Done;
                        return Ok(());
                    }
                    *state = Scp::Body {
                        name: name.unwrap().to_string(),
                        left: size.unwrap().parse().unwrap(),
                        data: Vec::new(),
                    };
                    session.data(channel, vec![0])?;
                    if matches!(state, Scp::Body { left: 0, .. }) {
                        let Scp::Body { name, data, .. } = std::mem::replace(state, Scp::Done) else { unreachable!() };
                        *state = Scp::Trailer { name, data };
                    }
                }
                Scp::Body { name, left, data } => {
                    let n = (*left as usize).min(input.len());
                    data.extend_from_slice(&input[..n]);
                    input = &input[n..];
                    *left -= n as u64;
                    if *left == 0 {
                        let (name, data) = (std::mem::take(name), std::mem::take(data));
                        *state = Scp::Trailer { name, data };
                    }
                }
                Scp::Trailer { name, data } => {
                    assert_eq!(input[0], 0, "scp data must end with a zero byte");
                    input = &input[1..];
                    self.board.files.lock().unwrap().push((dir.clone(), name.clone(), std::mem::take(data)));
                    *state = Scp::Done;
                    session.data(channel, vec![0])?;
                }
                Scp::Done => break,
            }
        }
        Ok(())
    }

    async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        if self.scp.lock().unwrap().remove(&channel).is_some() {
            if !self.board.scp_no_status.load(Ordering::SeqCst) {
                session.exit_status_request(channel, 0)?;
            }
            session.eof(channel)?;
            session.close(channel)?;
        }
        Ok(())
    }

    async fn signal(
        &mut self,
        _channel: ChannelId,
        signal: russh::Sig,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.board.signals.lock().unwrap().push(format!("{signal:?}"));
        Ok(())
    }

    async fn channel_close(&mut self, channel: ChannelId, _session: &mut Session) -> Result<(), Self::Error> {
        self.scp.lock().unwrap().remove(&channel);
        self.board.closed.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        cols: u32,
        rows: u32,
        _pw: u32,
        _ph: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(channel, format!("resized:{cols}x{rows}").into_bytes())?;
        Ok(())
    }
}

pub(crate) async fn start_server() -> u16 {
    start_board(None).await.0
}

/// A board on a free local port. `preferred` replaces the server's algorithm lists.
pub(crate) async fn start_board(preferred: Option<Preferred>) -> (u16, Arc<Board>) {
    let mut config = server::Config {
        keys: vec![PrivateKey::from_openssh(HOST_KEY).unwrap()],
        auth_rejection_time: Duration::ZERO,
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    };
    if let Some(p) = preferred {
        config.preferred = p;
    }
    let config = Arc::new(config);
    let board = Arc::new(Board::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let b = board.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let config = config.clone();
            let handler = TestServer { board: b.clone(), scp: Arc::default() };
            tokio::spawn(async move {
                if let Ok(running) = server::run_stream(config, stream, handler).await {
                    let _ = running.await;
                }
            });
        }
    });
    (port, board)
}

/// Writes the known_hosts file of a [`Core`](crate::Core) config folder so that the test board's
/// host key is already trusted (no prompt).
pub(crate) fn trust_host(config_dir: &std::path::Path, port: u16) {
    let key = PrivateKey::from_openssh(HOST_KEY).unwrap().public_key().to_openssh().unwrap();
    std::fs::create_dir_all(config_dir).unwrap();
    std::fs::write(config_dir.join("known_hosts"), format!("[127.0.0.1]:{port} {key}\n")).unwrap();
}

/// The connection of a session to the test board.
pub(crate) fn ssh_connection(port: u16) -> crate::config::Connection {
    serde_json::from_value(serde_json::json!({
        "kind": "ssh", "host": "127.0.0.1", "port": port, "username": "tester", "auth": "password", "keepaliveSecs": 0
    }))
    .unwrap()
}
