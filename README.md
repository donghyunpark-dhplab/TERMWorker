# TermWorker

A clean, fast terminal for **Serial, SSH, Telnet and raw TCP**, built for embedded and network engineers.
Desktop app for Windows and Linux (Rust and egui; one native executable, no web view; English or Korean screens, following the OS language), tested on Windows 11 and
on Ubuntu 26.04 (development); the Linux packages are tested on clean Ubuntu 22.04 and 24.04. There is no
macOS build.

![TermWorker main window with saved sessions and a connected console](docs/images/main.png)

**Why it exists.** Bringing up boards and testing in the field, I kept wishing my terminal did a few things a little differently. TermWorker gathers those wishes into one tool. I am sharing the source as well, in the hope that it is of some help to people doing similar work.

Product page: https://dhplab.com/termworker/

**Download.** Installers are on the [Releases page](https://github.com/donghyunpark-dhplab/TERMWorker/releases):
a Windows setup program and Linux `.deb` / AppImage packages, with SHA-256 checksums. They are not code-signed
yet, so Windows SmartScreen may warn on first run ("More info" → "Run anyway"). `main` may be ahead of the
latest release; the manuals under `docs/manual/` are still drafts.

**Support** is best effort. Please report bugs and requests in
[GitHub issues](https://github.com/donghyunpark-dhplab/TERMWorker/issues); report security issues privately
as described in [SECURITY.md](SECURITY.md).

## Features

| Area | What works today |
|---|---|
| **Serial** | Port list with USB description and VID:PID · 300–3,000,000 baud · 5–8 data bits, parity, stop bits · RTS/CTS and XON/XOFF · DTR/RTS toggles and 250 ms Break in the status bar · **auto-reconnect when a USB-serial adapter is unplugged and plugged back in** (restores DTR/RTS) |
| **SSH** | Password, keyboard-interactive and private-key auth (encrypted keys supported) · host-key trust on first use with SHA-256 fingerprint · changed host keys are refused · keepalive · live window resize · **old device compatibility**, off by default and per session: SHA-1 key exchange, AES-CBC and HMAC-SHA1 for old Dropbear boards (never 3DES or DSS) |
| **Upload to board** | Per SSH session: files (paths or wildcards, the newest match), a board folder, and commands to run before and after the copy (`{file}`, `{files}`), one per step · one click in the status bar or Ctrl+Shift+Enter · a result window with each step's exit code and output; nothing is mixed into the terminal · also from scripts (`tab.upload`, `tab.exec`) |
| **Telnet** | RFC 854 with RFC 1143 option negotiation: NAWS (window size), TERMINAL-TYPE, SGA, ECHO, BINARY |
| **Raw TCP** | Byte-exact socket, for serial servers and debug ports |
| **Terminal** | terminal grid and VT parser from `alacritty_terminal`, drawn natively with egui · correct Korean/CJK wide characters · 20k-line scrollback · find in scrollback · copy-on-select and right-click paste (PuTTY / Tera Term style) |
| **Encodings** | UTF-8, CP949/EUC-KR, GB18030, Big5, Latin-1 and more, switchable live per tab |
| **Logging** | Raw bytes, plain text (escape sequences stripped), or **text with a millisecond timestamp per line** |
| **File transfer** | ZMODEM (CRC-32, streaming, resends only damaged data), YMODEM batch, XMODEM (checksum, CRC, 1K) — send and receive over every connection type · **ZMODEM starts by itself when you run `sz` or `rz`** on the remote side · progress panel with rate and time left · received names are sanitized and never overwrite existing files · implemented in-house (no GPL code) |
| **HDLC frames** | RFC 1662 async HDLC (7E flags, 7D escapes, FCS-16/FCS-32, optional FF 03): received frames listed in a side panel with time, length and FCS check while console text between them stays in the terminal · send a frame from hex or text · send a file as a run of frames (size and gap per frame) · save received payloads to a file |
| **Sessions** | Tabs · saved sessions with search · quick connect (`COM3 115200`, `root@10.0.0.1`, `telnet host:2323`, `raw host:5000`) · press Enter to reconnect a dropped session |
| **Scripts** | JavaScript (built-in QuickJS engine, nothing to install): `waitFor` with strings or regular expressions and timeouts, `command()` that returns a command's output, several sessions in one script (e.g. serial console + SSH), file transfer, HDLC frames, raw bytes for binary protocols (`bytes.read`, `bytes.readUntil`), DTR/RTS, logging, input dialogs, PASS/FAIL results · errors point at the script line · Stop ends any script · TypeScript definitions for editor completion ([docs/SCRIPTING.md](docs/SCRIPTING.md), [examples/scripts/](examples/scripts/)) |
| **Simulator** | Answers for a device on the open tab (serial, TCP, SSH, Telnet): a rule table, no coding. A rule fires when the received bytes end with its pattern (text, control character, hex bytes with `??` for any byte, one byte, or on start; the first matching rule in the table wins) and then runs a list of actions: send text or hex with placeholders for the loop counter and the received bytes (`{i}`, `{rx[2]}`), sleep, repeat N times or until a pattern arrives, wait for a pattern with a timeout, log, stop · per-rule choice to ignore or queue a match while the rule is still running · hit counts · rules saved as `.twsim` files · **Export as script** turns the table into a readable script · the same engine from scripts: `tab.simulator()` with `sim.on(pattern, fn)`, `sim.hex()`, `sim.stats()` ([docs/SCRIPTING.md](docs/SCRIPTING.md), [examples/scripts/simulator.js](examples/scripts/simulator.js)) |
| **TFTP server** | Built in, for U-Boot `tftpboot` and busybox `tftp`: serves one folder (RFC 1350 with blksize, timeout and tsize options) · uploads only when turned on, never over an existing file, never outside the folder · lists this PC's addresses and types `setenv serverip …` into the tab · warns when the PC's address goes away (a board reboot can drop the DHCP lease) · transfers with progress and speed · also from scripts (`tftp.start`, `tftp.waitFor`) · on Linux the .deb installs a small helper, `/usr/lib/TermWorker/termworker-bind69`, that opens UDP port 69 and hands it to TermWorker, so TermWorker itself runs without special permissions; any user on the PC can use the helper to open UDP port 69 (only that port, nothing else) · the AppImage has no helper: use a port above 1023 (U-Boot: `setenv tftpdstp`) |
| **PC network adapters** | Give the adapter cabled to a board a static address on the board's network, or put it back on DHCP, from the app (Windows: netsh after a UAC prompt; Linux: NetworkManager) · "Board link: no internet route" keeps the board from becoming the PC's default route · TermWorker remembers what it changed and can restore the previous setting |

Passwords and passphrases are never written to disk. TermWorker sends nothing over the network on its own:
no update checks, no telemetry.

![TermWorker's simulator answering AT commands and a hex frame from a rule table, with hit counts](docs/images/simulator.png)

## Loading an image into U-Boot

From the board's serial console, TermWorker covers the usual ways to get an image into U-Boot:

- **TFTP.** Start the built-in TFTP server from the status bar and pick the folder with your images.
  TermWorker lists this PC's addresses and types `setenv serverip …` into the tab; then run `tftpboot` at
  the U-Boot prompt. If the board is cabled straight to the PC, **PC network adapters** can give that
  adapter a static address on the board's network. On Linux, port 69 needs permission: the `.deb` sets
  this up; with the AppImage, use a port above 1023, and the `setenv` line TermWorker types into the tab
  then adds `setenv tftpdstp <port>` for U-Boot.
- **Over the serial line.** Type `loady <address>` (or `loadx`) at the U-Boot prompt, then choose
  **Transfer → Send file → YMODEM** (or XMODEM).
- **As a script.** The same steps can run unattended and end with PASS or FAIL
  ([examples/scripts/uboot-tftp-short.js](examples/scripts/uboot-tftp-short.js)):

```js
const s = tab;                                        // the serial tab the script runs in
await s.waitFor("Hit any key", { timeout: 0 });      // power the board on
s.send(" ");                                          // stop autoboot
await s.waitFor(/=> $/);
await s.command("setenv serverip 192.168.1.10; setenv ipaddr 192.168.1.1", { prompt: /=> $/ });
s.sendLine("tftpboot 0x80000000 fw.bin");
const r = await s.waitForAny([/Bytes transferred = (\d+) /, /TIMEOUT|not found/], { timeout: 120000 });
await ui.result(r.index === 0 ? "PASS" : "FAIL", r.match);
```

![TermWorker running a script on a U-Boot console, with the PASS result in the Script output panel](docs/images/script.png)

## Documentation

| Document | Language | |
|---|---|---|
| [docs/manual/TermWorker-User-Manual.md](docs/manual/TermWorker-User-Manual.md) | English | draft |
| [docs/manual/AN-001-Scripting.md](docs/manual/AN-001-Scripting.md) | English | draft application note: scripting |
| [docs/SCRIPTING.md](docs/SCRIPTING.md) | Korean | script API reference |
| [docs/LINUX.md](docs/LINUX.md) | Korean | building and testing on Ubuntu/Debian |
| [examples/scripts/](examples/scripts/) | English | example scripts and `termworker.d.ts` |

## Roadmap

1. SSH agent / Pageant, jump hosts, port forwarding, SFTP browser.
2. Triggers (e.g. run a script on `Hit any key`), keystroke recording to script, Python scripts over the same API, command-line script runs; hex view, multi-port split view.
3. Settings UI (fonts, themes, keybindings), OS keychain for saved passwords.
4. Releases: code signing, auto-update.

## Development

Prerequisites: Rust 1.95 or newer; on Windows the MSVC build tools. Node.js is needed only for the scripts under `scripts/` (third-party notices, public export). On Linux see [docs/LINUX.md](docs/LINUX.md).

```bash
cargo run -p tw-app                                  # run the app
cargo test --workspace                               # tests, incl. end-to-end SSH / Telnet / TCP against local servers
cargo clippy --workspace --all-targets -- -D warnings
node scripts/gen-third-party-notices.mjs --check     # THIRD-PARTY-NOTICES.txt is up to date
powershell -NoProfile -ExecutionPolicy Bypass -File installeruild.ps1   # Windows: release build + NSIS installer (needs NSIS)
bash scripts/release/linux/build.sh                  # Linux: .deb and AppImage in an Ubuntu 22.04 container
```

### Layout

```
crates/tw-app/src/       the egui app (binary `termworker`): window, sidebar, tabs, status bar, dialogs, terminal view (term/),
                          UI texts in English and Korean (i18n/), About window (about.rs)
crates/tw-model/src/      pure logic: session profiles, quick connect, settings.json, simulator rules
crates/tw-core/src/       Rust core (no UI toolkit): everything below
  core.rs                   Core: sessions, tabs, scripts, TFTP; the logic behind the UI commands
  events.rs / rt.rs         event sinks (SessionSink, CoreEvent, UiRequest replies), tokio runtime
  session_state.rs          link state, reconnect-on-Enter, notices, log continuation (what a UI drives)
  session.rs                decoding, logging, batching, session events
  codec.rs / logger.rs      character sets, log writer + ANSI stripper
  transfer/                 xymodem.rs, zmodem.rs, crc.rs: file transfer protocols (blocking code on their own thread)
                            link.rs: connects a transfer to a session with flow control
  transport/                serial.rs, ssh.rs, telnet.rs, tcp.rs (actor per connection)
                            serial_win.rs: overlapped Windows serial I/O · serial_unix.rs: serialport
                            serial_hw_tests.rs: hardware-in-the-loop tests (ignored by default)
  script/                   JavaScript scripts: QuickJS engine per run (mod.rs), user API (prelude.js), tests
  tftp/                     built-in TFTP server and its tests
  netcfg.rs                 this PC's adapters: addresses, static IP / DHCP (netsh, nmcli)
examples/scripts/         example scripts and termworker.d.ts (editor completion)
```

Saved sessions live in the OS app-config directory (`sessions.json`); TermWorker keeps its own `known_hosts` next to it.

## License

TermWorker is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
TermWorker by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.

The TermWorker name and the DHPLab logo are not covered by these
licences and may not be used for other products without permission.

Third-party components and their licences are listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) (also in the About window).