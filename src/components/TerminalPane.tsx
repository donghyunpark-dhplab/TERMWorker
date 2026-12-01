import { useEffect, useRef, useState, useSyncExternalStore, type RefObject } from "react";

import { formatBytes, formatDuration, PROTOCOL_LABEL } from "../lib/transfer";
import type { TermSession } from "../terminal/TermSession";
import { useElementWidth } from "./fitTier";
import { HdlcPanel } from "./HdlcPanel";
import { IconChevronDown, IconChevronUp, IconClose, IconSearch, IconTransfer } from "./Icons";

interface Props {
  session: TermSession;
  active: boolean;
  findOpen: boolean;
  onCloseFind: () => void;
}

/**
 * The HDLC panel sits beside the terminal only while the terminal keeps this
 * many columns next to it at its narrowest; otherwise it goes under the terminal.
 */
const SIDE_MIN_COLS = 60;
/** The HDLC panel's narrowest width beside the terminal (styles.css .hdlc-panel min-width). */
const HDLC_SIDE_MIN = 300;
/** The pane's left and right padding and the gap before the panel (styles.css). */
const SIDE_EXTRA = 10 + 2 + 8;
/** xterm's scrollbar, which FitAddon leaves out of the columns. */
const SCROLLBAR = 14;
/** Width of a terminal cell before xterm has measured one: the 14 px font is about this wide. */
const CELL_FALLBACK = 8.4;

/** Width of one terminal cell in CSS pixels, read from xterm's screen (cols × cell wide). */
function cellWidth(session: TermSession): number {
  const screen = session.term.element?.querySelector<HTMLElement>(".xterm-screen");
  const w = screen ? parseFloat(screen.style.width) : NaN;
  const cols = session.term.cols;
  return w > 0 && cols > 0 ? w / cols : CELL_FALLBACK;
}

/**
 * Side by side or stacked, from the pane's own width (not the window's): side by
 * side while the panel at its narrowest still leaves the terminal SIDE_MIN_COLS
 * columns. A hidden pane (width 0) keeps the layout it had. Returns the layout
 * and, side by side, the terminal's least width so the panel narrows first.
 */
function useHdlcLayout(pane: RefObject<HTMLElement | null>, session: TermSession) {
  const width = useElementWidth(pane);
  const [stacked, setStacked] = useState(false);
  const minTerm = Math.ceil(SIDE_MIN_COLS * cellWidth(session)) + SCROLLBAR;
  const next = width > 0 ? width < minTerm + SIDE_EXTRA + HDLC_SIDE_MIN : stacked;
  if (next !== stacked) setStacked(next); // React re-renders at once, before the browser paints
  return { stacked, minTerm };
}

export function TerminalPane({ session, active, findOpen, onCloseFind }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const paneRef = useRef<HTMLDivElement>(null);
  useSyncExternalStore(session.subscribe, session.getSnapshot);
  const hdlc = session.hdlcPanelOpen;
  const { stacked, minTerm } = useHdlcLayout(paneRef, session);

  useEffect(() => {
    if (hostRef.current) session.attach(hostRef.current);
  }, [session]);

  useEffect(() => {
    if (!active) return;
    const id = requestAnimationFrame(() => session.focus());
    return () => cancelAnimationFrame(id);
  }, [active, session]);

  return (
    <div
      ref={paneRef}
      className={`terminal-pane ${active ? "" : "hidden"} ${hdlc ? (stacked ? "with-below" : "with-side") : ""}`}
    >
      <div ref={hostRef} className="terminal-host" style={hdlc && !stacked ? { minWidth: minTerm } : undefined} />
      {hdlc && <HdlcPanel session={session} stacked={stacked} />}
      <TransferPanel session={session} />
      {active && findOpen && (
        <FindBar
          session={session}
          onClose={() => {
            session.search.clearDecorations();
            onCloseFind();
            session.focus();
          }}
        />
      )}
    </div>
  );
}

function FindBar({ session, onClose }: { session: TermSession; onClose: () => void }) {
  const [query, setQuery] = useState(session.term.getSelection());
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [notFound, setNotFound] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.select();
  }, []);

  const find = (dir: "next" | "prev", incremental = false) => {
    if (!query) {
      setNotFound(false);
      return;
    }
    const opts = { caseSensitive, incremental };
    const ok = dir === "next" ? session.search.findNext(query, opts) : session.search.findPrevious(query, opts);
    setNotFound(!ok);
  };

  return (
    <div className="findbar" onMouseDown={(e) => e.stopPropagation()}>
      <IconSearch size={14} className="muted" />
      <input
        ref={inputRef}
        className={`input ${notFound ? "not-found" : ""}`}
        value={query}
        placeholder="Find in scrollback"
        spellCheck={false}
        onChange={(e) => {
          setQuery(e.target.value);
          const ok = e.target.value ? session.search.findNext(e.target.value, { caseSensitive, incremental: true }) : true;
          setNotFound(!ok);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") find(e.shiftKey ? "prev" : "next");
          if (e.key === "Escape") {
            e.stopPropagation();
            onClose();
          }
        }}
      />
      <button
        className={`icon-btn toggle ${caseSensitive ? "on" : ""}`}
        title="Match case"
        onClick={() => setCaseSensitive((v) => !v)}
      >
        Aa
      </button>
      <button className="icon-btn" title="Previous (Shift+Enter)" onClick={() => find("prev")}>
        <IconChevronUp size={15} />
      </button>
      <button className="icon-btn" title="Next (Enter)" onClick={() => find("next")}>
        <IconChevronDown size={15} />
      </button>
      <button className="icon-btn" title="Close (Esc)" onClick={onClose}>
        <IconClose size={14} />
      </button>
    </div>
  );
}

/** Progress of a running file transfer, docked over the bottom of the terminal. */
function TransferPanel({ session }: { session: TermSession }) {
  useSyncExternalStore(session.subscribe, session.getSnapshot);
  const t = session.transfer;
  // Tick once a second so the clock runs while the remote side is silent.
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!t) return;
    const id = setInterval(() => setTick((n) => n + 1), 1000);
    return () => clearInterval(id);
  }, [t !== null]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!t) return null;

  const elapsed = Math.max(t.elapsedMs, Date.now() - session.transferStartedAt);
  const secs = t.elapsedMs / 1000;
  const rate = secs > 0.5 ? t.totalBytes / secs : 0;
  const pct = t.size ? Math.min(100, (t.bytes / t.size) * 100) : null;
  const left = t.size && rate > 0 ? ((t.size - t.bytes) / rate) * 1000 : null;
  const waiting = !t.file;

  return (
    <div className="transfer-panel" onMouseDown={(e) => e.stopPropagation()}>
      <div className="transfer-head">
        <IconTransfer size={14} />
        <span className="transfer-title">
          {t.sending ? "Sending" : "Receiving"} · {PROTOCOL_LABEL[t.protocol]}
        </span>
        <span className="grow" />
        <button className="btn small" onClick={() => session.cancelTransfer()}>
          Cancel
        </button>
      </div>
      <div className="transfer-file mono" title={t.path ?? undefined}>
        {waiting ? (t.sending ? "Waiting for the receiver to start…" : "Waiting for the sender…") : t.file}
        {t.filesDone > 0 && <span className="muted"> · file {t.filesDone + 1}</span>}
      </div>
      <div className={`transfer-bar ${pct === null ? "indeterminate" : ""}`}>
        <div style={{ width: pct === null ? undefined : `${pct}%` }} />
      </div>
      <div className="transfer-stats mono">
        <span>
          {formatBytes(t.bytes)}
          {t.size !== null && ` of ${formatBytes(t.size)}`}
        </span>
        {rate > 0 && <span>{formatBytes(rate)}/s</span>}
        <span className="grow" />
        <span>{left !== null ? `${formatDuration(left)} left` : formatDuration(elapsed)}</span>
      </div>
    </div>
  );
}
