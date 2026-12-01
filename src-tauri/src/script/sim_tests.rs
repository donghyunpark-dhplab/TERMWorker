//! The simulator (`tab.simulator()`, docs/SIMULATOR.md) against a host on a local
//! TCP port: the app's raw TCP tab plays the device, the test plays the host that
//! sends requests and checks the answers.
//!
//! The `sim_fixtures/*.js` files are what the rule table's generator
//! (src/lib/simulator.ts) makes of the `.twsim` files next to them; run
//! `node scripts/dev/simgen-test.mts` to check they are current.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::{Listener, Manager};

use super::tests::{app, open_raw, temp_dir, Finished};
use crate::script::{script_run_source, script_stop};

/// The host end of the line.
struct Peer {
    sock: TcpStream,
}

impl Peer {
    fn send(&mut self, bytes: &[u8]) {
        self.sock.write_all(bytes).unwrap();
    }

    /// Whatever arrives within `ms`.
    fn read_for(&mut self, ms: u64) -> Vec<u8> {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return out;
            }
            self.sock.set_read_timeout(Some(left)).unwrap();
            match self.sock.read(&mut buf) {
                Ok(0) => return out,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return out,
                Err(e) => panic!("read: {e}"),
            }
        }
    }

    /// Reads until `done(bytes)` or `ms` pass.
    fn read_until(&mut self, ms: u64, done: impl Fn(&[u8]) -> bool) -> Vec<u8> {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut out = Vec::new();
        let mut byte = [0u8; 1];
        while !done(&out) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            self.sock.set_read_timeout(Some(left)).unwrap();
            match self.sock.read(&mut byte) {
                Ok(1) => out.push(byte[0]),
                Ok(_) => break,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
                Err(e) => panic!("read: {e}"),
            }
        }
        out
    }

    /// Exactly `want` arrives (within 3 s).
    fn expect(&mut self, want: &[u8]) {
        let got = self.read_until(3000, |b| b.len() >= want.len());
        assert_eq!(got, want, "expected {:?}, got {:?}", String::from_utf8_lossy(want), String::from_utf8_lossy(&got));
    }

    /// Nothing arrives for `ms`.
    fn quiet(&mut self, ms: u64) {
        let got = self.read_for(ms);
        assert!(got.is_empty(), "expected nothing, got {got:02X?} {:?}", String::from_utf8_lossy(&got));
    }
}

struct SimRun {
    f: Finished,
    /// `data` of each `script:notify` event of kind "sim".
    notes: Vec<Value>,
}

/// Runs `source` from a raw TCP tab whose other end is `peer`. `peer` starts once
/// the simulator runs; afterwards the run is stopped with the Stop button unless
/// `ends_itself`.
fn run_sim(name: &str, source: &str, ends_itself: bool, peer: impl FnOnce(&mut Peer) + Send + 'static) -> SimRun {
    let dir = temp_dir(name);
    let app = app(&dir);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let host = std::thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        go_rx.recv_timeout(Duration::from_secs(10)).expect("the simulator did not start");
        peer(&mut Peer { sock });
    });
    open_raw(&app, "t1", port);
    std::thread::sleep(Duration::from_millis(200));

    let (state_tx, state_rx) = mpsc::channel::<Value>();
    let (out_tx, out_rx) = mpsc::channel::<String>();
    let (note_tx, note_rx) = mpsc::channel::<Value>();
    app.listen("script:state", move |e| {
        let _ = state_tx.send(serde_json::from_str(e.payload()).unwrap());
    });
    app.listen("script:output", move |e| {
        let v: Value = serde_json::from_str(e.payload()).unwrap();
        let _ = out_tx.send(format!("{}: {}", v["stream"].as_str().unwrap(), v["text"].as_str().unwrap()));
    });
    let go = std::sync::Mutex::new(Some(go_tx));
    app.listen("script:notify", move |e| {
        let v: Value = serde_json::from_str(e.payload()).unwrap();
        if v["kind"] == "sim" {
            if v["data"]["running"] == true {
                if let Some(tx) = go.lock().unwrap().take() {
                    let _ = tx.send(());
                }
            }
            let _ = note_tx.send(v["data"].clone());
        }
    });

    let run = script_run_source(
        app.handle().clone(),
        app.state(),
        format!("Simulator: {name}"),
        source.to_string(),
        Some(dir.display().to_string()),
        Some("t1".into()),
        Some("Device".into()),
        Some(Path::new(name).display().to_string()),
    )
    .unwrap();

    let peer_result = host.join();
    if !ends_itself || peer_result.is_err() {
        std::thread::sleep(Duration::from_millis(250)); // the last hit counts reach the UI
        script_stop(app.state(), run);
    }
    let finished = loop {
        let st = state_rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("{name} did not finish"));
        if st["run"] == run && st["running"] == false {
            std::thread::sleep(Duration::from_millis(50));
            break Finished {
                outcome: st["outcome"].as_str().unwrap().to_string(),
                message: st["message"].as_str().map(str::to_owned),
                output: out_rx.try_iter().collect(),
            };
        }
    };
    if let Err(panic) = peer_result {
        eprintln!("{name} output: {:#?}", finished.output);
        std::panic::resume_unwind(panic);
    }
    SimRun { f: finished, notes: note_rx.try_iter().collect() }
}

/// Hit counts per rule number in the last report.
fn last_hits(notes: &[Value]) -> Vec<(u64, u64)> {
    let last = notes.last().expect("no hit report");
    last["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["rule"].as_u64().unwrap(), h["hits"].as_u64().unwrap()))
        .collect()
}

fn has_line(output: &[String], part: &str) -> bool {
    output.iter().any(|l| l.contains(part))
}

/// Matching at the end, ??, table order, used-up bytes, placeholders, nested
/// repeats, disabled rules, logs and hit counts (generated from basic.twsim).
#[test]
fn sim_generated_basic() {
    let r = run_sim("basic.twsim", include_str!("sim_fixtures/basic.js"), false, |p| {
        // ?? and {rx[n]}, negative n, {rx[a:b]}
        p.send(&[0xaa, 0x55, 0x7f, 0x01]);
        p.expect(&[0x01, 0x7f, 0x01, 0x55, 0x7f]);
        p.quiet(100);
        // "55 01" and "01" both match: the upper rule runs, alone
        p.send(&[0x55, 0x01]);
        p.expect(b"A");
        p.quiet(100);
        p.send(&[0x01]);
        p.expect(b"B");
        // a pattern across chunks
        for b in b"AT\r" {
            p.send(&[*b]);
            std::thread::sleep(Duration::from_millis(30));
        }
        p.expect(b"OK\r\n");
        // {i} {i+1} {i-1} as bytes (& 0xFF)
        p.send(b"RPT");
        p.expect(&[0x00, 0x01, 0xff, 0x01, 0x02, 0x00, 0x02, 0x03, 0x01]);
        // {i}{j} as digits, {rx[0:2]}, {{, \x7F \xFF raw bytes
        p.send(b"TXT");
        let mut want = b"00,01,10,11,TX{}".to_vec();
        want.extend_from_slice(&[0x7f, 0xff, b'\r']);
        p.expect(&want);
        // Char ENQ → 06
        p.send(&[0x05]);
        p.expect(&[0x06]);
        // CC CC CC: the first two are used up, the third waits for a partner
        p.send(&[0xcc, 0xcc, 0xcc]);
        p.expect(b"c");
        p.quiet(150);
        p.send(&[0xcc]);
        p.expect(b"c");
        // a disabled rule does nothing
        p.send(b"OFF");
        p.quiet(150);
        p.send(b"LOG");
        p.expect(b"logged");
        p.quiet(200);
    });
    assert_eq!(r.f.outcome, "stopped", "{:?} {:?}", r.f.message, r.f.output);
    let out = &r.f.output;
    assert!(has_line(out, " #1 RX AA 55 7F 01"), "{out:#?}");
    assert!(has_line(out, " #1 TX 01 7F 01 55 7F"), "{out:#?}");
    assert!(has_line(out, " #10 got 4C 4F 47 last=47"), "{out:#?}");
    // HH:MM:SS.mmm at the start of log lines
    let rx = out.iter().find(|l| l.contains(" #2 RX 55 01")).expect("RX line");
    let stamp = &rx["out: ".len()..]["00:00:00.000".len()..];
    assert!(stamp.starts_with(" #2"), "{rx}");
    let hits = last_hits(&r.notes);
    assert_eq!(
        hits,
        vec![(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1), (8, 2), (10, 1)],
        "{:?}",
        r.notes.last()
    );
}

/// Repeat until (latched, at most N), Wait for (timeout, {rx} after it, in a loop),
/// Ignore and Queue (generated from flow.twsim).
#[test]
fn sim_generated_flow() {
    let r = run_sim("flow.twsim", include_str!("sim_fixtures/flow.js"), false, |p| {
        // The X before GO does not count: the loop only hears what comes after it starts.
        p.send(b"XGO");
        let dots = p.read_for(200);
        assert!(dots.len() >= 3 && dots.iter().all(|&b| b == b'.'), "{:?}", String::from_utf8_lossy(&dots));
        p.send(b"X");
        let rest = p.read_until(1000, |b| b.ends_with(b"!"));
        assert!(rest.ends_with(b"!") && rest.len() <= 3, "{:?}", String::from_utf8_lossy(&rest));
        p.quiet(150);
        // at most 3 times
        p.send(b"MAX");
        p.expect(b"mmm|");
        p.quiet(100);
        // Wait for times out: the rest of the rule does not run
        p.send(b"W");
        p.expect(b"w?");
        p.quiet(500);
        p.send(b"W");
        p.expect(b"w?");
        p.send(b"ok");
        p.expect(b"got ok");
        // Ignore: the second I comes while the rule runs
        p.send(b"II");
        p.expect(b"i<>");
        p.quiet(300);
        // Queue: it runs after
        p.send(b"QQ");
        p.expect(b"q<>q<>");
        p.quiet(150);
        // Wait for in a loop, {rx[0]} from each wait
        p.send(b"N");
        std::thread::sleep(Duration::from_millis(50));
        p.send(b"a\r");
        p.expect(b"a");
        p.send(b"b\r");
        p.expect(b"b");
        p.quiet(100);
    });
    assert_eq!(r.f.outcome, "stopped", "{:?} {:?}", r.f.message, r.f.output);
    assert!(has_line(&r.f.output, " #3 Wait for 6F 6B timed out after 300 ms"), "{:#?}", r.f.output);
    // matches while busy are counted too
    let hits = last_hits(&r.notes);
    assert_eq!(hits, vec![(1, 1), (2, 1), (3, 2), (4, 2), (5, 2), (6, 1)], "{:?}", r.notes.last());
}

/// An On start loop with no Sleep does not keep other rules from answering; the
/// Stop simulator action ends the run (generated from busy.twsim).
#[test]
fn sim_generated_busy_loop_and_stop() {
    let r = run_sim("busy.twsim", include_str!("sim_fixtures/busy.js"), true, |p| {
        p.expect(b"hello\r\n");
        for _ in 0..3 {
            let t = Instant::now();
            p.send(b"P");
            p.expect(b"pong");
            assert!(t.elapsed() < Duration::from_millis(500), "pong took {:?}", t.elapsed());
        }
        p.send(b"S");
        p.quiet(300);
    });
    assert_eq!(r.f.outcome, "done", "{:?} {:?}", r.f.message, r.f.output);
    assert!(has_line(&r.f.output, " #4 stopping"), "{:#?}", r.f.output);
    assert_eq!(r.notes.last().unwrap()["running"], false);
}

/// examples/scripts/simulator.js: the script API by hand.
#[test]
fn sim_example_script() {
    let r = run_sim("simulator.js", include_str!("../../../examples/scripts/simulator.js"), true, |p| {
        p.send(b"AT\r");
        p.expect(b"OK\r\n");
        p.send(b"ATI\r");
        p.expect(b"TermWorker simulated modem\r\nOK\r\n");
        // two requests: the second is queued behind the first
        p.send(&[0xaa, 0x55, 0x07, 0x01, 0xaa, 0x55, 0x08, 0x01]);
        let mut want = Vec::new();
        for id in [7u8, 8] {
            for n in 0..5u8 {
                want.extend_from_slice(&[0x01, n, id]);
            }
        }
        p.expect(&want);
        p.send(&[0x05]);
        p.expect(&[0x06]);
        p.send(&[0x02, 0x12, 0x34, 0x03]);
        p.expect(&[0x06, 0x26]);
        p.send(b"BYE\r");
        p.quiet(200);
    });
    assert_eq!(r.f.outcome, "done", "{:?} {:?}", r.f.message, r.f.output);
    let out = &r.f.output;
    assert!(has_line(out, "out: rule #3: 2 hits"), "{out:#?}");
    assert!(has_line(out, "out: rule #6: 1 hit"), "{out:#?}");
    assert!(has_line(out, " #3 RX AA 55 08 01  (queued: rule still running)"), "{out:#?}");
}

/// Errors in rules are reported with the line and do not end the simulator;
/// patterns of every kind; fromHex; Stop ends a busy simulator.
#[test]
fn sim_api_errors_and_patterns() {
    let source = r#"const sim = tab.simulator();
sim.on("E", () => {
  throw new Error("bad rule");
});
sim.on([0x10, 0x11], (m) => m.send(fromHex("01 02")));
sim.on(Uint8Array.of(0x12), (m) => m.send([sim.at(m.bytes, 5)]));
sim.on(0x13, (m) => m.send(sim.cat("x", 0x100 + 1, [2], Uint8Array.of(3))));
for (const bad of [() => sim.hex("AA G"), () => fromHex("??"), () => sim.on("", () => {}), () => sim.on(256, () => {})]) {
  try {
    bad();
    print("no error");
  } catch (e) {
    print("error", e.name);
  }
}
sim.onStart(async () => {
  for (;;) await sim.yield();
});
await sim.run();
"#;
    let r = run_sim("api", source, false, |p| {
        p.send(b"E");
        p.quiet(150);
        p.send(&[0x10, 0x11]);
        p.expect(&[0x01, 0x02]);
        p.send(&[0x12]);
        p.quiet(150);
        p.send(&[0x13]);
        p.expect(&[b'x', 0x01, 0x02, 0x03]);
    });
    assert_eq!(r.f.outcome, "stopped", "{:?} {:?}", r.f.message, r.f.output);
    let out = &r.f.output;
    assert!(has_line(out, "err: #1: Error: bad rule"), "{out:#?}");
    assert!(has_line(out, "Simulator: api:3"), "{out:#?}");
    assert!(has_line(out, "err: #3: RangeError: {rx[5]} is out of range: rx has 1 byte"), "{out:#?}");
    assert_eq!(out.iter().filter(|l| l.as_str() == "out: error SyntaxError").count(), 2, "{out:#?}");
    assert_eq!(out.iter().filter(|l| l.as_str() == "out: error TypeError").count(), 1, "{out:#?}");
    assert_eq!(out.iter().filter(|l| l.as_str() == "out: error RangeError").count(), 1, "{out:#?}");
}
