//! Measurement harness for the terminal widget (not shipped).
//!
//!   term_demo serve <port> [MB]        TCP source: waits for "go", streams MB megabytes of mixed text.
//!   term_demo run <addr> [options]     window that connects, runs idle / stream / idle and reports.
//!   term_demo page <png>               draws a static test page and saves a screenshot.
//! Options of `run`: --budget MS (feed time per frame, 0 = take all queued), --wake (repaint from the
//! reader thread per chunk, like the spike), --no-vsync, --size WxH, --results FILE.

#[path = "../src/term/mod.rs"]
mod term;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

fn main() -> eframe::Result {
    let v: Vec<String> = std::env::args().skip(1).collect();
    match v.first().map(String::as_str) {
        Some("serve") => {
            serve(v.get(1).map(String::as_str).unwrap_or("5556"), v.get(2).and_then(|s| s.parse().ok()).unwrap_or(50));
            Ok(())
        }
        Some("run") => run(&v[1..]),
        Some("page") => page(v.get(1).cloned().unwrap_or_else(|| "page.png".into())),
        _ => {
            eprintln!("usage: term_demo serve <port> [MB] | run <addr> [opts] | page <png>");
            Ok(())
        }
    }
}

// ---- source ---------------------------------------------------------------------------------------

fn gen_chunk(i: usize, out: &mut Vec<u8>) {
    let c = 31 + (i % 7);
    match i % 5 {
        0 => out.extend_from_slice(
            format!("\x1b[{c}m[{i:07}]\x1b[0m INFO  worker-{} request handled in {} ms path=/api/v1/items/{}\r\n", i % 13, i % 97, i * 7).as_bytes(),
        ),
        1 => out.extend_from_slice(
            format!("{i:07} \x1b[1;{c}m\u{d55c}\u{ae00}\x1b[0m \u{c548}\u{b155}\u{d558}\u{c138}\u{c694} \u{d130}\u{bbf8}\u{b110} \u{d14c}\u{c2a4}\u{d2b8} \u{bb38}\u{c7a5} {}\r\n", i % 31).as_bytes(),
        ),
        2 => out.extend_from_slice(
            format!("\u{2502} {:<24}\u{2502} {:>10} \u{2502} \x1b[32m{:>6}\x1b[0m \u{2502} {}\r\n", format!("item-{i}"), i * 3, i % 100, "\u{2588}".repeat(i % 20)).as_bytes(),
        ),
        3 => out.extend_from_slice(
            format!("\x1b[38;5;{}mThe quick brown fox jumps over the lazy dog {i} 0123456789 abcdefghijklmnopqrstuvwxyz\x1b[0m\r\n", 16 + i % 200).as_bytes(),
        ),
        _ => out.extend_from_slice(
            format!("\x1b[48;5;{}m  \x1b[0m {:#010x} {:#010x} {:#010x} {:#010x}\r\n", 16 + i % 200, i * 2654435761, i, i ^ 0xdead, i << 3).as_bytes(),
        ),
    }
}

fn serve(port: &str, mb: usize) {
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    eprintln!("serving {mb} MB on {port}");
    loop {
        let (mut s, _) = l.accept().expect("accept");
        let _ = s.set_nodelay(true);
        let mut buf = [0u8; 16];
        loop {
            match s.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if buf[..n].windows(2).any(|w| w == b"go") {
                        let mut sent = 0usize;
                        let mut i = 0usize;
                        let mut chunk = Vec::with_capacity(70_000);
                        while sent < mb * 1_000_000 {
                            chunk.clear();
                            while chunk.len() < 60_000 {
                                gen_chunk(i, &mut chunk);
                                i += 1;
                            }
                            if s.write_all(&chunk).is_err() {
                                break;
                            }
                            sent += chunk.len();
                        }
                        let _ = s.write_all(b"\r\nBENCHDONE\r\n");
                    }
                }
            }
        }
    }
}

// ---- process times --------------------------------------------------------------------------------

#[cfg(windows)]
fn cpu_seconds() -> f64 {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(h: isize, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
    }
    (k + u) as f64 / 1e7
}

#[cfg(not(windows))]
fn cpu_seconds() -> f64 {
    0.0
}

// ---- window ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Wait,
    Idle,
    Stream,
    Wait2,
    Idle2,
    Done,
}

struct Opts {
    addr: String,
    budget_ms: u64,
    wake: bool,
    vsync: bool,
    size: (f32, f32),
    results: String,
    idle_wait: u64,
}

struct Demo {
    view: term::TermView,
    opts: Opts,
    rx: mpsc::Receiver<Vec<u8>>,
    stream: TcpStream,
    carry: Vec<u8>,
    phase: Phase,
    phase_start: Instant,
    started: Instant,
    frames: u32,
    last_frame: Instant,
    intervals: Vec<f32>,
    bodies: Vec<f32>,
    cpu0: f64,
    fed: u64,
    tail: Vec<u8>,
    report: String,
}

fn pct(v: &mut [f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f32 * p) as usize]
}

impl Demo {
    fn new(cc: &eframe::CreationContext<'_>, opts: Opts) -> Self {
        let rep = worker_ui::fonts::install(&cc.egui_ctx, None);
        eprintln!("fonts: {}", rep.summary);
        let stream = TcpStream::connect(&opts.addr).expect("connect to `term_demo serve`");
        let _ = stream.set_nodelay(true);
        let mut rd = stream.try_clone().unwrap();
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let ctx = cc.egui_ctx.clone();
        let wake = opts.wake;
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            while let Ok(n) = rd.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
                if wake {
                    ctx.request_repaint();
                }
            }
        });
        let now = Instant::now();
        Self {
            view: term::TermView::new(term::TermOptions::default()),
            opts,
            rx,
            stream,
            carry: Vec::new(),
            phase: Phase::Wait,
            phase_start: now,
            started: now,
            frames: 0,
            last_frame: now,
            intervals: Vec::new(),
            bodies: Vec::new(),
            cpu0: cpu_seconds(),
            fed: 0,
            tail: Vec::new(),
            report: String::new(),
        }
    }

    /// Feeds queued data for up to the budget. True when data is still queued.
    fn pump(&mut self) -> bool {
        let t0 = Instant::now();
        let budget = Duration::from_millis(self.opts.budget_ms);
        loop {
            let Ok(chunk) = self.rx.try_recv() else { return false };
            self.fed += chunk.len() as u64;
            self.carry.extend_from_slice(&chunk);
            let text = match std::str::from_utf8(&self.carry) {
                Ok(s) => {
                    let s = s.to_owned();
                    self.carry.clear();
                    s
                }
                Err(e) => {
                    let n = e.valid_up_to();
                    let s = String::from_utf8_lossy(&self.carry[..n]).into_owned();
                    self.carry.drain(..n);
                    if self.carry.len() > 3 {
                        self.carry.clear();
                    }
                    s
                }
            };
            self.tail.extend_from_slice(&chunk[chunk.len().saturating_sub(40)..]);
            if self.tail.len() > 200 {
                self.tail.drain(..self.tail.len() - 80);
            }
            self.view.feed(&text);
            if self.opts.budget_ms > 0 && t0.elapsed() >= budget {
                return true;
            }
        }
    }

    fn reset_stats(&mut self) {
        self.frames = 0;
        self.intervals.clear();
        self.bodies.clear();
        self.phase_start = Instant::now();
        self.cpu0 = cpu_seconds();
        self.last_frame = Instant::now();
    }

    fn summary(&mut self, name: &str) {
        let secs = self.phase_start.elapsed().as_secs_f64();
        let cpu = cpu_seconds() - self.cpu0;
        let fps = self.frames as f64 / secs;
        let (i50, i95) = (pct(&mut self.intervals, 0.5), pct(&mut self.intervals, 0.95));
        let (b50, b95, bmax) = (pct(&mut self.bodies, 0.5), pct(&mut self.bodies, 0.95), pct(&mut self.bodies, 1.0));
        self.report += &format!(
            "{name}: {secs:.2}s, {} frames ({fps:.1} fps), frame interval ms p50={i50:.1} p95={i95:.1}, ui body ms p50={b50:.2} p95={b95:.2} max={bmax:.2}, CPU {cpu:.2}s ({:.0}% of one core)\n",
            self.frames,
            cpu / secs * 100.0
        );
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        let ctx = ui.ctx().clone();
        self.intervals.push(self.last_frame.elapsed().as_secs_f32() * 1000.0);
        self.last_frame = t0;
        self.frames += 1;
        let more = self.pump();
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            let out = self.view.show(ui, true);
            if !out.send.is_empty() {
                let _ = self.stream.write_all(&out.send);
            }
        });
        self.bodies.push(t0.elapsed().as_secs_f32() * 1000.0);
        let el = self.phase_start.elapsed();
        match self.phase {
            Phase::Wait => {
                if self.started.elapsed() > Duration::from_secs(3) {
                    self.phase = Phase::Idle;
                    self.reset_stats();
                }
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            Phase::Idle => {
                if el > Duration::from_secs(5) {
                    self.summary("idle before");
                    let _ = self.stream.write_all(b"go\r");
                    self.phase = Phase::Stream;
                    self.reset_stats();
                    self.fed = 0;
                }
                ctx.request_repaint_after(
                    Duration::from_millis(5100).saturating_sub(el).max(Duration::from_millis(20)),
                );
            }
            Phase::Stream => {
                if self.tail.windows(9).any(|w| w == b"BENCHDONE") && !more {
                    let secs = el.as_secs_f64();
                    self.report += &format!(
                        "stream: {:.1} MB in {:.2}s = {:.1} MB/s\n",
                        self.fed as f64 / 1e6,
                        secs,
                        self.fed as f64 / 1e6 / secs
                    );
                    self.summary("stream");
                    self.phase = Phase::Idle2;
                    self.reset_stats();
                    ctx.request_repaint_after(Duration::from_millis(100));
                    if self.opts.idle_wait > 0 {
                        self.phase = Phase::Wait2;
                    }
                } else if more || self.opts.wake {
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_millis(5));
                }
            }
            Phase::Wait2 => {
                if el > Duration::from_secs(self.opts.idle_wait) {
                    self.phase = Phase::Idle2;
                    self.reset_stats();
                }
                ctx.request_repaint_after(Duration::from_secs(1));
            }
            Phase::Idle2 => {
                if el > Duration::from_secs(5) {
                    self.summary("idle after");
                    self.report += &format!("history lines: {}\n", 0);
                    println!("{}", self.report);
                    let _ = std::fs::write(&self.opts.results, &self.report);
                    self.phase = Phase::Done;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ctx.request_repaint_after(
                    Duration::from_millis(5100).saturating_sub(el).max(Duration::from_millis(20)),
                );
            }
            Phase::Done => {}
        }
    }
}

fn run(args: &[String]) -> eframe::Result {
    let mut o = Opts {
        addr: args.first().cloned().unwrap_or_else(|| "127.0.0.1:5556".into()),
        budget_ms: 8,
        wake: false,
        vsync: true,
        size: (1100.0, 700.0),
        results: "term-demo-results.txt".into(),
        idle_wait: 0,
    };
    let mut i = 1;
    while i < args.len() {
        let nx = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--budget" => {
                o.budget_ms = nx.parse().unwrap_or(8);
                i += 1
            }
            "--wake" => o.wake = true,
            "--idle-wait" => {
                o.idle_wait = nx.parse().unwrap_or(0);
                i += 1
            }
            "--no-vsync" => o.vsync = false,
            "--results" => {
                o.results = nx;
                i += 1
            }
            "--size" => {
                if let Some((w, h)) = nx.split_once('x') {
                    o.size = (w.parse().unwrap_or(1100.0), h.parse().unwrap_or(700.0));
                }
                i += 1
            }
            _ => {}
        }
        i += 1;
    }
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("term_demo").with_inner_size([o.size.0, o.size.1]),
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: o.vsync, ..Default::default() },
        ..Default::default()
    };
    eframe::run_native("term_demo", native, Box::new(|cc| Ok(Box::new(Demo::new(cc, o)))))
}

// ---- static page + screenshot ----------------------------------------------------------------------

const PAGE: &str = "\x1b[1mTermWorker term_demo page\x1b[0m  Latin: Hamburgefonts 0123456789 gjpqy  \u{d55c}\u{ae00}: \u{d55c}\u{ae00}\u{c785}\u{b825}\u{ac00}\u{b098}\u{b2e4}\u{b77c} mixed HHH\u{ac00}\u{b098}\u{b2e4} abc\r\n\
\x1b[31mred \x1b[32mgreen \x1b[33myellow \x1b[34mblue \x1b[35mmagenta \x1b[36mcyan\x1b[0m \x1b[1;31mbold red\x1b[0m \x1b[4munder\x1b[0m \x1b[7minverse\x1b[0m \x1b[48;5;24m bg \x1b[0m\r\n\
\u{250c}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2510}  \u{2554}\u{2550}\u{2550}\u{2550}\u{2566}\u{2550}\u{2550}\u{2550}\u{2557}  \u{256d}\u{2500}\u{2500}\u{2500}\u{256e}  \u{250f}\u{2501}\u{2501}\u{2501}\u{2533}\u{2501}\u{2501}\u{2501}\u{2513}\r\n\
\u{2502} a \u{2502} b \u{2502}  \u{2551} a \u{2551} b \u{2551}  \u{2502} \u{d55c} \u{2502}  \u{2503} a \u{2503} b \u{2503}\r\n\
\u{251c}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2524}  \u{2560}\u{2550}\u{2550}\u{2550}\u{256c}\u{2550}\u{2550}\u{2550}\u{2563}  \u{2570}\u{2500}\u{2500}\u{2500}\u{256f}  \u{2523}\u{2501}\u{2501}\u{2501}\u{254b}\u{2501}\u{2501}\u{2501}\u{252b}\r\n\
\u{2502} c \u{2502} d \u{2502}  \u{2551} c \u{2551} d \u{2551}  \u{2591}\u{2592}\u{2593}\u{2588}\u{2580}\u{2584}\u{258c}\u{2590}\u{2596}\u{259c}  \u{2503} c \u{2503} d \u{2503}\r\n\
\u{2514}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2518}  \u{255a}\u{2550}\u{2550}\u{2550}\u{2569}\u{2550}\u{2550}\u{2550}\u{255d}  \u{28ff}\u{2847}\u{2801}  \u{2517}\u{2501}\u{2501}\u{2501}\u{253b}\u{2501}\u{2501}\u{2501}\u{251b}\r\n\
\u{2588}\u{2588}\u{2588}\u{2588}\r\n\u{2588}\u{2588}\u{2588}\u{2588}\r\n\u{2593}\u{2593}\u{2593}\u{2593}\r\n";

struct Page {
    view: term::TermView,
    path: String,
    frames: u32,
    shot: bool,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for Page {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            self.view.show(ui, true);
        });
        self.frames += 1;
        if self.frames == 10 && !self.shot {
            self.shot = true;
            let (p, d) = (self.path.clone(), self.done.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                save_png(&p, &img);
                d.store(true, std::sync::atomic::Ordering::SeqCst);
            })));
        }
        if self.done.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

fn page(path: String) -> eframe::Result {
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("term_demo page").with_inner_size([900.0, 300.0]),
        ..Default::default()
    };
    eframe::run_native(
        "term_demo page",
        native,
        Box::new(move |cc| {
            worker_ui::fonts::install(&cc.egui_ctx, None);
            let mut view = term::TermView::new(term::TermOptions::default());
            view.feed(PAGE);
            Ok(Box::new(Page { view, path, frames: 0, shot: false, done: Default::default() }))
        }),
    )
}

fn save_png(path: &str, img: &egui::ColorImage) {
    let f = std::fs::File::create(path).expect("png file");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width() as u32, img.height() as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().unwrap();
    let data: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&data).unwrap();
}
