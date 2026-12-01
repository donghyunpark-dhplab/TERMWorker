import { useEffect, useRef, useSyncExternalStore } from "react";
import { message, save } from "@tauri-apps/plugin-dialog";

import { api } from "../lib/api";
import { encodingLabel, ENCODINGS, KIND_LABEL } from "../lib/profiles";
import type { LinkState, LogMode } from "../lib/types";
import type { TermSession } from "../terminal/TermSession";
import { scripts } from "../lib/script";
import { simulators } from "../lib/simstore";
import { tftp } from "../lib/tftp";
import { pickFilesToSend, pickReceiveDest, PROTOCOL_LABEL } from "../lib/transfer";
import type { TransferProtocol } from "../lib/types";
import { useElementWidth, useFitTier } from "./fitTier";
import { IconMore, IconRecord, IconTransfer } from "./Icons";
import { usePopover } from "./popover";
import { ScriptMenu } from "./Script";
import { SimButton } from "./SimulatorPanel";
import { TftpButton } from "./TftpPanel";

const STATE_LABEL: Record<LinkState, string> = {
  connecting: "Connecting",
  connected: "Connected",
  reconnecting: "Waiting for device",
  disconnected: "Disconnected",
};

export function StatusBar({ session }: { session: TermSession | null }) {
  if (!session) {
    return (
      <footer className="statusbar">
        <span className="muted">No session</span>
        <span className="grow" />
        <TftpButton />
        <ScriptMenu tab={null} />
      </footer>
    );
  }
  return <SessionStatus key={session.tabId} s={session} />;
}

/*
 * The bar is one row that never wraps or scrolls, so on narrow windows it gives
 * way in measured steps (useFitTier). The footer gets `fold-1` … `fold-N` for
 * every tier reached, and styles.css hides by those classes, so every item
 * stays mounted (an open menu survives a re-fit):
 *
 *   tier 0  everything; the summary shrinks first, with an ellipsis
 *   tier 1  state word, separator and summary hidden (the dot's title has
 *           them); the script chip shows only its glyph; Transfer and Log
 *           show only their icons
 *   tier 2  TFTP, HDLC and Transfer move into the More (⋯) menu; the kind
 *           label is hidden
 *   tier 3  Simulator and Options move into More as well; Script shows only
 *           its glyph
 *   tier 4  (serial tabs) Break moves into More; DTR and RTS stay
 *
 * The state dot, Script, More, Encoding, Log and the size always stay.
 */
const FOLD_MORE = 2;
const FOLD_SIM_OPTIONS = 3;
const FOLD_BREAK = 4;

function SessionStatus({ s }: { s: TermSession }) {
  useSyncExternalStore(s.subscribe, s.getSnapshot);
  // These stores change what the bar shows (and so what fits).
  useSyncExternalStore(scripts.subscribe, scripts.getSnapshot);
  useSyncExternalStore(tftp.subscribe, tftp.getSnapshot);
  useSyncExternalStore(simulators.subscribe, simulators.getSnapshot);
  const conn = s.profile.connection;
  const isSerial = conn.kind === "serial";
  const live = s.state === "connected";
  const summary = s.state === "connected" || !s.message ? s.summary : s.message;
  const stateText = `${STATE_LABEL[s.state]} · ${KIND_LABEL[conn.kind]} · ${summary}`;

  const bar = useRef<HTMLElement>(null);
  const width = useElementWidth(bar);
  const active = tftp.activeCount;
  const size = `${s.cols}×${s.rows}`;
  // Whatever can change the width the items need. Not the summary or the
  // script chip's text: those shrink with an ellipsis and never overflow.
  const fitKey = [
    width,
    s.state,
    conn.kind,
    scripts.running.length > 0,
    tftp.status.running,
    active > 0 ? String(active).length : 0,
    !!simulators.peek(s.tabId)?.running,
    !!s.transfer,
    !!s.hdlc,
    !!s.logPath,
    s.profile.options.encoding,
    size.length,
  ].join("|");
  const tier = useFitTier(bar, fitKey, isSerial ? FOLD_BREAK : FOLD_SIM_OPTIONS);
  const folds = Array.from({ length: tier }, (_, i) => `fold-${i + 1}`).join(" ");

  return (
    <footer ref={bar} className={`statusbar ${folds}`}>
      <span className={`state-dot ${s.state}`} title={stateText} />
      <span className="status-state">{STATE_LABEL[s.state]}</span>
      <span className="status-sep" />
      <span className="status-kind" title={summary}>
        {KIND_LABEL[conn.kind]}
      </span>
      <span className="status-summary" title={s.message ?? s.summary}>
        {summary}
      </span>

      <span className="grow" />

      {isSerial && (
        <span className="status-group">
          <SignalToggle label="DTR" on={s.signals.dtr} disabled={!live} onClick={() => s.setSignal("dtr", !s.signals.dtr)} />
          <SignalToggle
            label="RTS"
            on={s.signals.rts}
            disabled={!live || conn.flowControl === "hardware"}
            onClick={() => s.setSignal("rts", !s.signals.rts)}
          />
          <button className="status-btn fold-at-4" disabled={!live} title={BREAK_TITLE} onClick={() => s.sendBreak()}>
            Break
          </button>
        </span>
      )}

      <span className="status-slot fold-at-2">
        <TftpButton />
      </span>
      <span className="status-slot fold-at-3">
        <SimButton tab={s} />
      </span>
      <ScriptMenu tab={s} />
      <TransferMenu s={s} folded={tier >= FOLD_MORE} />
      <button className={`status-btn fold-at-2 ${s.hdlc ? "hdlc-on" : ""}`} title={hdlcTitle(s)} onClick={() => s.setHdlcPanel(!s.hdlcPanelOpen)}>
        HDLC
      </button>
      <OptionsMenu s={s} folded={tier >= FOLD_SIM_OPTIONS} />
      <MoreMenu s={s} tier={tier} />
      <EncodingMenu s={s} />
      <LogButton s={s} />
      <span className="status-size mono" title="Terminal size (columns × rows)">
        {size}
      </span>
    </footer>
  );
}

const BREAK_TITLE = "Send a 250 ms break signal";
const hdlcTitle = (s: TermSession) => (s.hdlcPanelOpen ? "Hide the HDLC frame panel" : "Show the HDLC frame panel");

/**
 * A menu whose button the bar has folded away (display: none) closes, so it
 * does not linger unseen and catch the next Escape. Not at once: a re-fit
 * passes through tier 0 before it settles (all before paint), and the menu
 * must survive that.
 */
function useCloseWhenFolded(open: boolean, setOpen: (open: boolean) => void, folded: boolean) {
  useEffect(() => {
    if (!open || !folded) return;
    const id = requestAnimationFrame(() => setOpen(false));
    return () => cancelAnimationFrame(id);
  }, [open, folded, setOpen]);
}

/**
 * What the bar has folded away on a narrow window, each doing exactly what its
 * own button does. Lit like the folded buttons while any of them is active.
 */
function MoreMenu({ s, tier }: { s: TermSession; tier: number }) {
  const { open, setOpen, ref } = usePopover();
  useCloseWhenFolded(open, setOpen, tier < FOLD_MORE);
  const close = () => setOpen(false);
  const sim = tier >= FOLD_SIM_OPTIONS;
  const brk = tier >= FOLD_BREAK;
  const simRunning = sim && !!simulators.peek(s.tabId)?.running;

  const busy: string[] = [];
  if (tftp.status.running) busy.push("TFTP server running");
  if (simRunning) busy.push("simulator running");
  if (s.hdlc) busy.push("HDLC decoding on");
  if (s.transfer) busy.push("file transfer running");
  const items = ["TFTP", sim && "Simulator", "HDLC", brk && "Break", sim && "Options", "Transfer"].filter(Boolean).join(", ");
  const mark = s.transfer ? "recording" : tftp.status.running || simRunning ? "more-ok" : s.hdlc ? "hdlc-on" : "";

  return (
    <span className="popover-anchor status-more" ref={ref}>
      <button
        className={`status-btn ${mark}`}
        title={`More: ${items}${busy.length ? ` (${busy.join(", ")})` : ""}`}
        onClick={() => setOpen(!open)}
      >
        <IconMore size={15} />
        {mark && <span className="more-dot" />}
      </button>
      {open && (
        <div className="popover up right more-menu">
          <TftpButton menu onDone={close} />
          {sim && <SimButton tab={s} menu onDone={close} />}
          <button
            className={`menu-item ${s.hdlcPanelOpen ? "checked" : ""} ${s.hdlc ? "hdlc-on" : ""}`}
            title={hdlcTitle(s)}
            onClick={() => {
              s.setHdlcPanel(!s.hdlcPanelOpen);
              close();
            }}
          >
            HDLC frame panel
          </button>
          {brk && (
            <button
              className="menu-item"
              disabled={s.state !== "connected"}
              title={BREAK_TITLE}
              onClick={() => {
                s.sendBreak();
                close();
              }}
            >
              Send break
            </button>
          )}
          {sim && (
            <>
              <div className="menu-sep" />
              <div className="menu-heading">Terminal options</div>
              <OptionsEntries s={s} close={close} />
            </>
          )}
          <div className="menu-sep" />
          <TransferEntries s={s} close={close} />
        </div>
      )}
    </span>
  );
}

function SignalToggle({ label, on, disabled, onClick }: { label: string; on: boolean; disabled: boolean; onClick: () => void }) {
  return (
    <button
      className={`status-btn signal ${on ? "on" : ""}`}
      disabled={disabled}
      title={`${label} is ${on ? "asserted" : "cleared"} — click to toggle`}
      onClick={onClick}
    >
      <span className="led" />
      {label}
    </button>
  );
}

function EncodingMenu({ s }: { s: TermSession }) {
  const { open, setOpen, ref } = usePopover();
  return (
    <span className="popover-anchor" ref={ref}>
      <button className="status-btn" title="Character encoding" onClick={() => setOpen(!open)}>
        {encodingLabel(s.profile.options.encoding)}
      </button>
      {open && (
        <div className="popover up">
          {ENCODINGS.map((e) => (
            <button
              key={e.value}
              className={`menu-item ${e.value === s.profile.options.encoding ? "checked" : ""}`}
              onClick={() => {
                void s.setEncoding(e.value);
                setOpen(false);
              }}
            >
              {e.label}
            </button>
          ))}
        </div>
      )}
    </span>
  );
}

function OptionsMenu({ s, folded }: { s: TermSession; folded: boolean }) {
  const { open, setOpen, ref } = usePopover();
  useCloseWhenFolded(open, setOpen, folded);
  return (
    <span className="popover-anchor fold-at-3" ref={ref}>
      <button className="status-btn" title="Terminal options" onClick={() => setOpen(!open)}>
        Options
      </button>
      {open && (
        <div className="popover up">
          <OptionsEntries s={s} close={() => setOpen(false)} />
        </div>
      )}
    </span>
  );
}

/** The Options menu's entries; also a section of the More menu. */
function OptionsEntries({ s, close }: { s: TermSession; close: () => void }) {
  const o = s.profile.options;
  return (
    <>
      <button className={`menu-item ${o.localEcho ? "checked" : ""}`} onClick={() => s.setOption("localEcho", !o.localEcho)}>
        Local echo
      </button>
      <button className={`menu-item ${o.implicitCr ? "checked" : ""}`} onClick={() => s.setOption("implicitCr", !o.implicitCr)}>
        Treat LF as CR+LF
      </button>
      <div className="menu-sep" />
      <button
        className="menu-item"
        onClick={() => {
          s.clear();
          close();
        }}
      >
        Clear scrollback
      </button>
    </>
  );
}

const LOG_MODES: { mode: LogMode; label: string; hint: string }[] = [
  { mode: "timestamped", label: "Text with timestamps", hint: "[2026-01-31 09:15:02.123] per line" },
  { mode: "text", label: "Plain text", hint: "Escape sequences removed" },
  { mode: "raw", label: "Raw bytes", hint: "Exactly as received" },
];

function LogButton({ s }: { s: TermSession }) {
  const { open, setOpen, ref } = usePopover();

  const start = async (mode: LogMode) => {
    setOpen(false);
    try {
      const defaultPath = await api.defaultLogPath(s.title);
      const path = await save({
        title: "Save session log",
        defaultPath,
        filters: [{ name: "Log files", extensions: ["log", "txt"] }],
      });
      if (path) await s.startLog(path, mode);
    } catch (e) {
      await message(String(e), { title: "Logging", kind: "error" });
    }
  };

  return (
    <span className="popover-anchor" ref={ref}>
      <button
        className={`status-btn ${s.logPath ? "recording" : ""}`}
        title={s.logPath ? `Logging to ${s.logPath}` : "Start logging this session"}
        disabled={!s.canLog && !s.logPath}
        onClick={() => setOpen(!open)}
      >
        <IconRecord size={12} />
        <span className="status-label">{s.logPath ? "REC" : "Log"}</span>
      </button>
      {open && (
        <div className="popover up right">
          {s.logPath ? (
            <>
              <div className="menu-note mono">{s.logPath}</div>
              <button
                className="menu-item"
                onClick={() => {
                  void s.stopLog();
                  setOpen(false);
                }}
              >
                Stop logging
              </button>
            </>
          ) : (
            LOG_MODES.map((m) => (
              <button key={m.mode} className="menu-item two-line" onClick={() => void start(m.mode)}>
                <span>{m.label}</span>
                <span className="menu-hint">{m.hint}</span>
              </button>
            ))
          )}
        </div>
      )}
    </span>
  );
}

const SEND_PROTOCOLS: TransferProtocol[] = ["zmodem", "ymodem", "xmodem", "xmodem1k"];
const RECEIVE_PROTOCOLS: TransferProtocol[] = ["zmodem", "ymodem", "xmodem"];

const RECEIVE_HINT: Partial<Record<TransferProtocol, string>> = {
  zmodem: "Into a folder · usually starts by itself when you run sz",
  ymodem: "Into a folder · the sender names the files",
  xmodem: "Into one file you name · CRC, checksum and 1K blocks",
};

const PROTOCOL_HINT: Record<TransferProtocol, string> = {
  zmodem: "Linux rz / sz · fastest, resends only damaged data",
  ymodem: "U-Boot loady · several files with names",
  xmodem: "U-Boot loadx · bootloaders, 128-byte blocks",
  xmodem1k: "1 KB blocks · faster XMODEM",
};

function TransferMenu({ s, folded }: { s: TermSession; folded: boolean }) {
  const { open, setOpen, ref } = usePopover();
  useCloseWhenFolded(open, setOpen, folded);
  return (
    <span className="popover-anchor fold-at-2" ref={ref}>
      <button
        className={`status-btn ${s.transfer ? "recording" : ""}`}
        title="Send or receive files (ZMODEM, YMODEM, XMODEM)"
        disabled={!s.canTransfer}
        onClick={() => setOpen(!open)}
      >
        <IconTransfer size={13} />
        <span className="status-label">Transfer</span>
      </button>
      {open && (
        <div className="popover up right transfer-menu">
          <TransferEntries s={s} close={() => setOpen(false)} />
        </div>
      )}
    </span>
  );
}

/**
 * The Transfer menu's entries; also a section of the More menu, where they are
 * disabled whenever the Transfer button would be.
 */
function TransferEntries({ s, close }: { s: TermSession; close: () => void }) {
  const off = !s.canTransfer;

  const send = async (p: TransferProtocol) => {
    close();
    try {
      const files = await pickFilesToSend(p);
      if (files?.length) await s.sendFiles(p, files);
    } catch (e) {
      await message(String(e), { title: "File transfer", kind: "error" });
    }
    s.focus();
  };

  const receive = async (p: TransferProtocol) => {
    close();
    try {
      const dest = await pickReceiveDest(p);
      if (dest) await s.receiveFiles(p, dest);
    } catch (e) {
      await message(String(e), { title: "File transfer", kind: "error" });
    }
    s.focus();
  };

  return (
    <>
      <div className="menu-heading">Send file</div>
      {SEND_PROTOCOLS.map((p) => (
        <button key={`s-${p}`} className="menu-item two-line" disabled={off} onClick={() => void send(p)}>
          <span>{PROTOCOL_LABEL[p]}…</span>
          <span className="menu-hint">{PROTOCOL_HINT[p]}</span>
        </button>
      ))}
      <div className="menu-sep" />
      <div className="menu-heading">Receive file</div>
      {RECEIVE_PROTOCOLS.map((p) => (
        <button key={`r-${p}`} className="menu-item two-line" disabled={off} onClick={() => void receive(p)}>
          <span>{PROTOCOL_LABEL[p]}…</span>
          <span className="menu-hint">{RECEIVE_HINT[p]}</span>
        </button>
      ))}
    </>
  );
}
