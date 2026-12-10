//! A local SSH "test board" for demos and screenshots on a PC without an SSH server.
//!
//! ```text
//! cargo run -p tw-core --example test_board -- [--port 2222] [--legacy-only] [--no-scp]
//! ```
//!
//! * Listens on 127.0.0.1 only. Login: user `root`, password `test`.
//! * A throwaway host key is generated at start and kept in memory only.
//! * Shell: banner, prompt `root@board:~# `, echoes typed text, answers `ls /tmp` and `uname -a`.
//! * Exec: `scp -t <dir>` (files kept in an in-memory /tmp), `ls`, `md5sum`, `sleep N`, `false`,
//!   `echo`, `exit N`, `noexit` (closes without an exit status); anything else is "not found".
//! * `--no-scp`: scp is missing (exit 127), to see the upload fallback.
//! * `--legacy-only`: only SHA-1 key exchange, AES-CBC and HMAC-SHA1 are offered, so the
//!   "Old device compatibility" box is needed on the client.
//!
//! Stop it with Ctrl+C. Nothing is written to disk.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Msg, Session};
use russh::{cipher, kex, mac, Channel, ChannelId, Preferred};
use tokio::net::TcpListener;

const USER: &str = "root";
const PASSWORD: &str = "test";
const PROMPT: &str = "root@board:~# ";

#[derive(Clone, Copy)]
struct Options {
    no_scp: bool,
}

/// The board's in-memory file system: full path -> content.
type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

enum Scp {
    Header(Vec<u8>),
    Body { name: String, left: u64, data: Vec<u8> },
    Trailer { name: String, data: Vec<u8> },
    Done,
}

#[derive(Clone)]
struct Board {
    opts: Options,
    files: Files,
    scp: Arc<Mutex<HashMap<ChannelId, (String, Scp)>>>,
    /// Typed-but-unsent shell lines, per shell channel.
    shells: Arc<Mutex<HashMap<ChannelId, String>>>,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(s).replace("'\\''", "'")
}

/// A fake but stable 128-bit hash in hex.
fn fake_md5(data: &[u8]) -> String {
    let mut out = String::new();
    for seed in [0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4] {
        let mut h = seed;
        for b in data {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        out.push_str(&format!("{h:016x}"));
    }
    out
}

/// The result of an exec command.
struct Reply {
    out: String,
    err: String,
    /// `None`: close without an exit status.
    status: Option<u32>,
    delay: Duration,
}

impl Reply {
    fn new(out: &str, err: &str, status: u32) -> Self {
        Reply { out: out.into(), err: err.into(), status: Some(status), delay: Duration::ZERO }
    }
}

fn not_found(cmd: &str) -> Reply {
    let name = cmd.split_whitespace().next().unwrap_or("");
    Reply::new("", &format!("sh: {name}: not found\n"), 127)
}

/// Receive time of each stored file, formatted like BusyBox `ls -l` ("Dec  9 23:01").
fn received() -> &'static Mutex<HashMap<String, String>> {
    static T: std::sync::OnceLock<Mutex<HashMap<String, String>>> = std::sync::OnceLock::new();
    T.get_or_init(Mutex::default)
}

impl Board {
    fn ls(&self, args: &str) -> Reply {
        let files = self.files.lock().unwrap();
        let arg = args.split_whitespace().rfind(|a| !a.starts_with('-')).unwrap_or("/tmp");
        let arg = unquote(arg);
        if let Some(data) = files.get(&arg) {
            if args.split_whitespace().any(|a| a.starts_with('-') && a.contains('l')) {
                let when = received().lock().unwrap().get(&arg).cloned().unwrap_or_default();
                let line = format!("-rw-r--r--    1 {:<8} {:<8} {:>9} {when} {arg}\n", "root", "root", data.len());
                return Reply::new(&line, "", 0);
            }
            return Reply::new(&format!("{arg}\n"), "", 0);
        }
        let dir = arg.trim_end_matches('/');
        let prefix = format!("{dir}/");
        let names: Vec<&str> =
            files.keys().filter_map(|p| p.strip_prefix(&prefix)).filter(|n| !n.contains('/')).collect();
        if names.is_empty() && dir != "/tmp" && !dir.is_empty() {
            return Reply::new("", &format!("ls: {arg}: No such file or directory\n"), 1);
        }
        Reply::new(&names.iter().map(|n| format!("{n}\n")).collect::<String>(), "", 0)
    }

    fn exec(&self, cmd: &str) -> Reply {
        let cmd = cmd.trim();
        let (name, rest) = cmd.split_once(char::is_whitespace).map_or((cmd, ""), |(a, b)| (a, b.trim()));
        match name {
            "ls" => self.ls(rest),
            "md5sum" => {
                let file = unquote(rest);
                match self.files.lock().unwrap().get(&file) {
                    Some(data) => Reply::new(&format!("{}  {file}\n", fake_md5(data)), "", 0),
                    None => Reply::new("", &format!("md5sum: {file}: No such file or directory\n"), 1),
                }
            }
            "sleep" => match rest.parse::<f64>() {
                Ok(n) if n >= 0.0 => Reply { delay: Duration::from_secs_f64(n.min(3600.0)), ..Reply::new("", "", 0) },
                _ => Reply::new("", "sleep: invalid number\n", 1),
            },
            "false" => Reply::new("", "", 1),
            "true" => Reply::new("", "", 0),
            "echo" => Reply::new(&format!("{}\n", rest.replace(['\'', '"'], "")), "", 0),
            "exit" => Reply::new("", "", rest.parse().unwrap_or(0)),
            "noexit" => Reply { status: None, ..Reply::new("", "", 0) },
            _ => not_found(cmd),
        }
    }

    /// One shell command line.
    fn shell_line(&self, line: &str) -> String {
        let line = line.trim();
        match line {
            "" => String::new(),
            "uname -a" => "Linux board 5.15.0 armv7l GNU/Linux\r\n".into(),
            _ if line == "ls /tmp" || line.starts_with("ls /tmp ") => {
                let r = self.ls("/tmp");
                r.out.replace('\n', "\r\n")
            }
            _ => format!("sh: {}: not found\r\n", line.split_whitespace().next().unwrap_or("")),
        }
    }
}

impl server::Handler for Board {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == USER && password == PASSWORD { Auth::Accept } else { Auth::reject() })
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
        session.channel_success(channel)?;
        self.shells.lock().unwrap().insert(channel, String::new());
        session.data(channel, format!("Test board shell (simulated)\r\n{PROMPT}").into_bytes())?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let cmd = String::from_utf8_lossy(data).to_string();
        session.channel_success(channel)?;
        if let Some(dir) = cmd.strip_prefix("scp -t ") {
            if self.opts.no_scp {
                let r = not_found("scp");
                session.extended_data(channel, 1, r.err.into_bytes())?;
                session.exit_status_request(channel, 127)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else {
                self.scp.lock().unwrap().insert(channel, (unquote(dir), Scp::Header(Vec::new())));
                session.data(channel, vec![0])?;
            }
            return Ok(());
        }
        let reply = self.exec(&cmd);
        let handle = session.handle();
        tokio::spawn(async move {
            tokio::time::sleep(reply.delay).await;
            if !reply.out.is_empty() {
                let _ = handle.data(channel, reply.out.into_bytes()).await;
            }
            if !reply.err.is_empty() {
                let _ = handle.extended_data(channel, 1, reply.err.into_bytes()).await;
            }
            if let Some(code) = reply.status {
                let _ = handle.exit_status_request(channel, code).await;
            }
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
        });
        Ok(())
    }

    async fn data(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        // Shell: echo typed text, run a line on Enter.
        if self.shells.lock().unwrap().contains_key(&channel) {
            let mut out = Vec::new();
            let mut close = false;
            {
                let mut shells = self.shells.lock().unwrap();
                let line = shells.get_mut(&channel).unwrap();
                for &b in data {
                    match b {
                        b'\r' | b'\n' => {
                            out.extend_from_slice(b"\r\n");
                            let cmd = std::mem::take(line);
                            if cmd.trim() == "exit" {
                                close = true;
                                break;
                            }
                            out.extend_from_slice(self.shell_line(&cmd).as_bytes());
                            out.extend_from_slice(PROMPT.as_bytes());
                        }
                        0x7f | 0x08 => {
                            if line.pop().is_some() {
                                out.extend_from_slice(b"\x08 \x08");
                            }
                        }
                        0x20..=0x7e => {
                            line.push(b as char);
                            out.push(b);
                        }
                        _ => {}
                    }
                }
            }
            if !out.is_empty() {
                session.data(channel, out)?;
            }
            if close {
                self.shells.lock().unwrap().remove(&channel);
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            }
            return Ok(());
        }

        let mut scps = self.scp.lock().unwrap();
        let Some((dir, state)) = scps.get_mut(&channel) else {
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
                    let (Some(mode), Some(size), Some(name)) = (mode, size.and_then(|s| s.parse::<u64>().ok()), name)
                    else {
                        session.data(channel, b"\x01scp: protocol error\n".to_vec())?;
                        *state = Scp::Done;
                        return Ok(());
                    };
                    if !mode.starts_with('C') {
                        session.data(channel, b"\x01scp: protocol error\n".to_vec())?;
                        *state = Scp::Done;
                        return Ok(());
                    }
                    *state = Scp::Body { name: name.to_string(), left: size, data: Vec::new() };
                    session.data(channel, vec![0])?;
                    if size == 0 {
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
                    input = &input[1..]; // the terminating zero byte
                    let path = format!("{}/{name}", dir.trim_end_matches('/'));
                    self.files.lock().unwrap().insert(path.clone(), std::mem::take(data));
                    let when = chrono::Local::now().format("%b %e %H:%M").to_string();
                    received().lock().unwrap().insert(path.clone(), when);
                    println!("scp: received {path}");
                    // Ready for the next file header (or end of input).
                    *state = Scp::Header(Vec::new());
                    session.data(channel, vec![0])?;
                }
                Scp::Done => break,
            }
        }
        Ok(())
    }

    async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        if self.scp.lock().unwrap().remove(&channel).is_some() {
            session.exit_status_request(channel, 0)?;
            session.eof(channel)?;
            session.close(channel)?;
        }
        Ok(())
    }

    async fn channel_close(&mut self, channel: ChannelId, _session: &mut Session) -> Result<(), Self::Error> {
        self.scp.lock().unwrap().remove(&channel);
        self.shells.lock().unwrap().remove(&channel);
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        _cols: u32,
        _rows: u32,
        _pw: u32,
        _ph: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Seed of the --fixed-key host key (32 bytes, public on purpose).
const FIXED_SEED: [u8; 32] = *b"TermWorker test board fixed key!";

/// Only the old algorithms: SHA-1 key exchange, AES-CBC, HMAC-SHA1.
fn legacy_only() -> Preferred {
    Preferred {
        kex: Cow::Borrowed(&[kex::DH_G14_SHA1, kex::DH_G1_SHA1]),
        cipher: Cow::Borrowed(&[cipher::AES_128_CBC, cipher::AES_192_CBC, cipher::AES_256_CBC]),
        mac: Cow::Borrowed(&[mac::HMAC_SHA1, mac::HMAC_SHA1_ETM]),
        ..Preferred::DEFAULT
    }
}

fn usage() -> ! {
    eprintln!("usage: test_board [--port N] [--legacy-only] [--no-scp] [--fixed-key] [--learn-known-hosts FILE]");
    std::process::exit(2);
}

#[tokio::main]
async fn main() {
    let mut port: u16 = 2222;
    let mut legacy = false;
    let mut opts = Options { no_scp: false };
    let mut fixed_key = false;
    let mut learn: Option<std::path::PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
            "--legacy-only" => legacy = true,
            "--no-scp" => opts.no_scp = true,
            "--fixed-key" => fixed_key = true,
            "--learn-known-hosts" => learn = Some(args.next().map(Into::into).unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }

    let key = if fixed_key {
        // A published, throwaway key: the same on every start, so a known_hosts line stays valid
        // across restarts (upgrade tests). Never use it for anything else.
        PrivateKey::from(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&FIXED_SEED))
    } else {
        PrivateKey::random(&mut rand_core::UnwrapErr(getrandom::SysRng), Algorithm::Ed25519)
            .expect("host key generation")
    };
    if let Some(path) = learn {
        // Writes the host line exactly as TermWorker does when the user trusts a key.
        russh::keys::known_hosts::learn_known_hosts_path("127.0.0.1", port, key.public_key(), &path)
            .expect("write known_hosts");
        println!("Learned 127.0.0.1:{port} into {}", path.display());
        return;
    }
    let mut config = server::Config {
        keys: vec![key],
        auth_rejection_time: Duration::from_millis(200),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    };
    if legacy {
        config.preferred = legacy_only();
    }
    let config = Arc::new(config);

    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on 127.0.0.1:{port}: {e}");
            std::process::exit(1);
        }
    };
    println!("Test board listening on 127.0.0.1:{port}");
    println!("Login: user \"{USER}\", password \"{PASSWORD}\"");
    println!(
        "Mode: {}{}",
        if legacy { "legacy algorithms only" } else { "default algorithms" },
        if opts.no_scp { ", scp missing" } else { "" }
    );

    let files: Files = Arc::default();
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            break;
        };
        let config = config.clone();
        let handler = Board { opts, files: files.clone(), scp: Arc::default(), shells: Arc::default() };
        tokio::spawn(async move {
            if let Ok(running) = server::run_stream(config, stream, handler).await {
                let _ = running.await;
            }
        });
    }
}
