import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode, type RefObject } from "react";
import { ask } from "@tauri-apps/plugin-dialog";

import { baseName, simulators, type SimTab } from "../lib/simstore";
import {
  ACTION_LABEL,
  blocking,
  CONTROL_CHARS,
  fieldKey,
  isRepeat,
  LIMITS,
  newAction,
  newRule,
  problemMap,
  summary,
  TRIGGER_LABEL,
  triggerText,
  type Action,
  type ActionType,
  type Pattern,
  type PatternKind,
  type Problem,
  type Rule,
  type TriggerKind,
} from "../lib/simulator";
import type { TermSession } from "../terminal/TermSession";
import { ResizeEdge, usePanelHeight } from "./PanelResizer";
import { useFitTier } from "./fitTier";
import { usePopover } from "./popover";
import { IconChevronDown, IconChevronUp, IconClose, IconIndent, IconOutdent, IconPlay, IconPlus, IconStop, IconTrash } from "./Icons";

function useSims() {
  useSyncExternalStore(simulators.subscribe, simulators.getSnapshot);
  return simulators;
}

/** Rules are edited in place; this tells the views. */
const changed = () => simulators.changed();

/**
 * Status bar: opens the tab's Simulator panel; lit while the simulator runs.
 * With `menu` it is an item of the status bar's More menu instead (narrow
 * windows), doing the same; `onDone` then closes that menu.
 */
export function SimButton({ tab, menu, onDone }: { tab: TermSession; menu?: boolean; onDone?: () => void }) {
  const s = useSims();
  const t = s.peek(tab.tabId);
  const running = !!t?.running;
  const title = running
    ? `Simulator running: ${s.title(t!)}`
    : t?.panelOpen
      ? "Hide the Simulator panel"
      : "Simulator: answer what this tab receives, like a device would";
  const toggle = () => {
    s.setPanel(tab.tabId, !t?.panelOpen);
    onDone?.();
  };
  if (menu) {
    return (
      <button className={`menu-item ${t?.panelOpen ? "checked" : ""} ${running ? "sim-on" : ""}`} title={title} onClick={toggle}>
        Simulator
        {running && <span className="tftp-dot" />}
      </button>
    );
  }
  return (
    <button className={`status-btn ${running ? "sim-on" : ""}`} title={title} onClick={toggle}>
      {running && <span className="tftp-dot" />}
      Simulator
    </button>
  );
}

const noSession = () => () => {};
const noSnapshot = () => 0;

/** Docked under the terminal, for the active tab. */
export function SimulatorPanel({ tab }: { tab: TermSession | null }) {
  const s = useSims();
  // Start follows the tab's connection.
  useSyncExternalStore(tab?.subscribe ?? noSession, tab?.getSnapshot ?? noSnapshot);
  const t = tab ? s.peek(tab.tabId) : undefined;
  if (!tab || !t?.panelOpen) return null;
  return <Panel tab={tab} t={t} />;
}

/** Default height, and the least that still shows the tools and two or three rules. */
const SIM_HEIGHT = 350;
const SIM_MIN = 150;

/** Export button glyph, shown instead of its text in the narrowest header. lucide "file-code". */
function IconExport() {
  return (
    <svg
      className="sim-export-icon"
      width={14}
      height={14}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M10 12.5 8 15l2 2.5" />
      <path d="m14 12.5 2 2.5-2 2.5" />
      <path d="M14 2v4a2 2 0 0 0 2 2h4" />
      <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7z" />
    </svg>
  );
}

/*
 * The header is one row that never wraps, so it gives way in steps, by what
 * fits (useFitTier). Tier 0 shows everything. Tier 1 (`tight`) shortens the
 * Export label and hides the Log label. Tier 2 (`narrow`) also drops the state
 * word, the title and file name, the "to apply" of Restart (one text run, like
 * Export's label), the Export text (a glyph stays), the problem message and the
 * paddings. Start/Stop and the close button always stay. The file name and the
 * badge shrink on their own first.
 */
const HEADER_TIERS = 2;

/**
 * Below this width the rule table's fixed columns (648 px) leave "Do" too little:
 * the table and the action editor go compact (styles.css .sim-panel.compact).
 * The table narrows its columns and scrolls sideways, On and # staying put; the
 * action rows wrap.
 */
const COMPACT_WIDTH = 768;

function usePanelWidth(ref: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(10_000);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => setWidth(el.clientWidth);
    read();
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return width;
}

function Panel({ tab, t }: { tab: TermSession; t: SimTab }) {
  const s = simulators;
  const ref = useRef<HTMLElement>(null);
  const [height, setHeight] = usePanelHeight("simulator", SIM_HEIGHT);
  const width = usePanelWidth(ref);
  const problems = s.problems(t);
  const marks = problemMap(problems);
  const blockers = blocking(t.file, problems);
  const cannot = s.cannotStart(t, tab);
  const dirty = s.dirty(t);
  const stale = s.stale(t);
  const head = useRef<HTMLElement>(null);
  const tier = useFitTier(head, `${width}|${stale}|${blockers.length > 0}|${s.title(t)}|${dirty}|${t.running}`, HEADER_TIERS);
  const tight = tier >= 1;
  const narrow = tier >= 2;
  const rule = t.selected !== null ? t.file.rules[t.selected] : undefined;

  return (
    <section
      ref={ref}
      className={`sim-panel ${tight ? "tight" : ""} ${narrow ? "narrow" : ""} ${width < COMPACT_WIDTH ? "compact" : ""}`}
      style={{ height }}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <ResizeEdge panel={ref} min={SIM_MIN} fallback={SIM_HEIGHT} onResize={setHeight} />
      <header ref={head} className="script-head sim-head">
        <span className="script-title sim-title">Simulator</span>
        <span className="sim-file" title={t.path ?? "Not saved yet"}>
          <span className="sim-file-name">{s.title(t)}</span>
          {dirty && (
            <span className="sim-dirty" title="Unsaved changes">
              ●
            </span>
          )}
        </span>
        <span className={`sim-state ${t.running ? "on" : ""}`}>{t.running ? "Running" : "Stopped"}</span>
        {stale && (
          <button className="btn tiny sim-restart" title="The rules changed since Start" onClick={() => void s.start(tab)}>
            {narrow ? "Restart" : "Restart to apply"}
          </button>
        )}
        <span className="sim-tools">
          {t.running ? (
            <button className="btn small" onClick={() => s.stop(tab.tabId)}>
              <IconStop size={13} />
              Stop
            </button>
          ) : (
            <button className="btn small primary" disabled={!!cannot} title={cannot ?? `Answer on ${tab.title}`} onClick={() => void s.start(tab)}>
              <IconPlay size={13} />
              Start
            </button>
          )}
          <button className="btn small" onClick={() => void s.newFile(tab.tabId)}>
            New
          </button>
          <OpenButton tabId={tab.tabId} />
          <button className="btn small" onClick={() => void s.saveFile(tab.tabId)}>
            Save
          </button>
          <button className="btn small" onClick={() => void s.saveFile(tab.tabId, true)}>
            Save as…
          </button>
          <button className="btn small" disabled={blockers.length > 0} title="Save the rules as a script you can change" onClick={() => void s.exportScript(tab.tabId)}>
            <IconExport />
            <span className="sim-export-label">{tight ? "Export…" : "Export as script…"}</span>
          </button>
          <label className="check sim-log" title="Log each match (RX) and what is sent (TX) to the script output">
            <input
              type="checkbox"
              checked={t.file.log}
              onChange={(e) => {
                t.file.log = e.target.checked;
                changed();
              }}
            />
            <span>Log matches</span>
          </label>
        </span>
        {blockers.length > 0 && (
          <ProblemBadge problems={blockers} rules={t.file.rules} onPick={(r) => ((t.selected = r), changed())} />
        )}
        <span className="grow" />
        <button className="icon-btn" title="Hide (the simulator keeps running)" onClick={() => s.setPanel(tab.tabId, false)}>
          <IconClose size={14} />
        </button>
      </header>

      <div className="sim-body">
        <RuleTable t={t} marks={marks} />
        {rule ? (
          <ActionEditor key={t.selected} rule={rule} index={t.selected!} marks={marks} />
        ) : (
          <div className="sim-editor sim-empty muted">
            {t.file.rules.length ? "Select a rule to edit what it does." : "Add a rule: what to wait for, and what to send back."}
          </div>
        )}
      </div>
    </section>
  );
}

/**
 * Why Start is off, in the header: a line of its own would push the table and
 * editor down each time it comes and goes. The fields themselves are marked red.
 */
function ProblemBadge({ problems, rules, onPick }: { problems: Problem[]; rules: Rule[]; onPick: (rule: number) => void }) {
  const first = problems[0];
  const lines = problems
    .slice(0, 12)
    .map((p) => `#${p.rule + 1} ${p.path ? describePath(rules[p.rule], p.path) : "When received"}: ${p.message}`);
  if (problems.length > lines.length) lines.push(`and ${problems.length - lines.length} more`);
  return (
    <button
      className="sim-problems-badge"
      title={`Start is off until these are fixed:\n${lines.join("\n")}`}
      onClick={() => onPick(first.rule)}
    >
      <span className="sim-problems-dot" />
      {/* One text run (no flex gap inside it): "2 problems: #1 message", the message is what the ellipsis eats. */}
      <span className="sim-problems-text">
        {problems.length === 1 ? "1 problem" : `${problems.length} problems`}: #{first.rule + 1} {first.message}
      </span>
    </button>
  );
}

function describePath(rule: Rule | undefined, path: number[]): string {
  let list = rule?.actions ?? [];
  let a: Action | undefined;
  for (const i of path) {
    a = list[i];
    list = a && isRepeat(a) ? a.actions : [];
  }
  return `action ${path.map((i) => i + 1).join(".")}${a ? ` (${ACTION_LABEL[a.type]})` : ""}`;
}

function OpenButton({ tabId }: { tabId: string }) {
  const s = simulators;
  const { open, setOpen, ref } = usePopover();
  return (
    <span className="popover-anchor sim-split" ref={ref}>
      <button className="btn small" onClick={() => void s.openFile(tabId)}>
        Open…
      </button>
      <button className="btn small sim-split-arrow" title="Recent files" disabled={!s.recent.length} onClick={() => setOpen(!open)}>
        <IconChevronDown size={13} />
      </button>
      {open && (
        <div className="popover down sim-recent">
          <div className="menu-heading">Recent</div>
          {s.recent.map((p) => (
            <button
              key={p}
              className="menu-item two-line"
              title={p}
              onClick={() => {
                setOpen(false);
                void s.openFile(tabId, p);
              }}
            >
              <span>{baseName(p)}</span>
              <span className="menu-hint mono">{p.length > 48 ? `…${p.slice(-47)}` : p}</span>
            </button>
          ))}
        </div>
      )}
    </span>
  );
}

// ------------------------------------------------------------------ rules

const TRIGGER_KINDS: TriggerKind[] = ["text", "char", "hex", "byte", "start"];
const PATTERN_KINDS: PatternKind[] = ["text", "char", "hex", "byte"];
const PLACEHOLDER: Record<PatternKind, string> = {
  text: "AT\\r",
  char: "ACK, NAK, ENQ, or one character",
  hex: "AA 55 ?? 01",
  byte: "05",
};

function PatternFields({
  value,
  kinds,
  error,
  onChange,
}: {
  value: { kind: TriggerKind; value: string };
  kinds: TriggerKind[];
  error?: string;
  onChange: () => void;
}) {
  return (
    <span className="sim-pattern">
      <select
        className="input small sim-kind"
        value={value.kind}
        onChange={(e) => {
          value.kind = e.target.value as TriggerKind;
          onChange();
        }}
      >
        {kinds.map((k) => (
          <option key={k} value={k}>
            {TRIGGER_LABEL[k]}
          </option>
        ))}
      </select>
      {value.kind !== "start" && (
        <input
          className={`input small mono sim-value ${error ? "invalid" : ""}`}
          value={value.value}
          placeholder={PLACEHOLDER[value.kind]}
          title={error ?? hintFor(value.kind)}
          spellCheck={false}
          list={value.kind === "char" ? "sim-chars" : undefined}
          onChange={(e) => {
            value.value = e.target.value;
            onChange();
          }}
        />
      )}
    </span>
  );
}

function hintFor(kind: TriggerKind): string {
  switch (kind) {
    case "text":
      return "Text, matched as UTF-8. Escapes: \\r \\n \\t \\0 \\xNN \\\\";
    case "char":
      return "One character, or a control character name";
    case "hex":
      return "Bytes in hex; ?? is any byte";
    case "byte":
      return "One byte in hex";
    case "start":
      return "Runs once when the simulator starts";
  }
}

function RuleTable({ t, marks }: { t: SimTab; marks: Map<string, string> }) {
  const rules = t.file.rules;
  const move = (i: number, d: number) => {
    const j = i + d;
    if (j < 0 || j >= rules.length) return;
    [rules[i], rules[j]] = [rules[j], rules[i]];
    if (t.selected === i) t.selected = j;
    else if (t.selected === j) t.selected = i;
    changed();
  };
  const remove = async (i: number) => {
    const r = rules[i];
    if (r.actions.length && !(await ask(`Delete rule #${i + 1} and its actions?`, { title: "Simulator", kind: "warning", okLabel: "Delete" }))) return;
    rules.splice(i, 1);
    if (t.selected !== null && t.selected >= rules.length) t.selected = rules.length ? rules.length - 1 : null;
    changed();
  };
  const showHits = t.run !== null;

  return (
    <div className="sim-rules">
      <table className="sim-table">
        <thead>
          <tr>
            <th className="sim-c-on" title="Use this rule">
              On
            </th>
            <th className="sim-c-n">#</th>
            <th className="sim-c-when">When received</th>
            <th>Do</th>
            <th className="sim-c-if">If running</th>
            <th className="sim-c-hits">Hits</th>
            <th className="sim-c-move" />
          </tr>
        </thead>
        <tbody>
          {rules.map((r, i) => {
            const err = marks.get(fieldKey(i, null, "trigger"));
            const bad = [...marks.keys()].some((k) => k.startsWith(`${i}/`));
            const sum = summary(r.actions);
            return (
              <tr
                key={rowKey(r)}
                className={`${t.selected === i ? "selected" : ""} ${r.enabled ? "" : "off"}`}
                onClick={() => {
                  if (t.selected !== i) {
                    t.selected = i;
                    changed();
                  }
                }}
              >
                <td className="sim-c-on">
                  <input
                    type="checkbox"
                    checked={r.enabled}
                    onChange={(e) => {
                      r.enabled = e.target.checked;
                      changed();
                    }}
                  />
                </td>
                <td className={`sim-c-n mono ${bad ? "bad" : ""}`}>{i + 1}</td>
                <td className="sim-c-when">
                  <PatternFields value={r.trigger} kinds={TRIGGER_KINDS} error={err} onChange={changed} />
                </td>
                <td className="sim-do" title={sum}>
                  {sum}
                </td>
                <td className="sim-c-if">
                  <select
                    className="input small"
                    value={r.ifRunning}
                    disabled={r.trigger.kind === "start"}
                    title="When the rule matches again while it still runs"
                    onChange={(e) => {
                      r.ifRunning = e.target.value as Rule["ifRunning"];
                      changed();
                    }}
                  >
                    <option value="ignore">Ignore</option>
                    <option value="queue">Queue</option>
                  </select>
                </td>
                <td className="sim-c-hits mono">{showHits && r.enabled ? (t.hits.get(i + 1) ?? 0) : ""}</td>
                <td className="sim-c-move">
                  <button className="icon-btn" title="Move up (earlier rules win)" disabled={i === 0} onClick={() => move(i, -1)}>
                    <IconChevronUp size={14} />
                  </button>
                  <button className="icon-btn" title="Move down" disabled={i === rules.length - 1} onClick={() => move(i, 1)}>
                    <IconChevronDown size={14} />
                  </button>
                  <button className="icon-btn" title="Delete rule" onClick={() => void remove(i)}>
                    <IconTrash size={14} />
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <div className="sim-rules-foot">
        <button
          className="btn tiny"
          onClick={() => {
            rules.push(newRule());
            t.selected = rules.length - 1;
            changed();
          }}
        >
          <IconPlus size={12} />
          Add rule
        </button>
        {rules.length > 1 && <span className="menu-hint">Rules are tried from the top: put longer patterns first.</span>}
      </div>
      <datalist id="sim-chars">
        {Object.keys(CONTROL_CHARS).map((n) => (
          <option key={n} value={n} />
        ))}
      </datalist>
    </div>
  );
}

/** Stable React keys for rules and actions, which are edited in place. */
const keys = new WeakMap<object, number>();
let nextKey = 0;
function rowKey(o: object): number {
  let k = keys.get(o);
  if (k === undefined) keys.set(o, (k = ++nextKey));
  return k;
}

// ------------------------------------------------------------------ actions

const ACTION_TYPES: ActionType[] = ["sendText", "sendHex", "sleep", "repeat", "repeatUntil", "waitFor", "log", "stop"];
const ACTION_HINT: Record<ActionType, string> = {
  sendText: "Text with \\r \\n \\xNN and {i} {rx} {rx[0]}",
  sendHex: "Bytes like 01 {i} {rx[2]}",
  sleep: "Pause, in milliseconds",
  repeat: "The actions inside, N times ({i} counts from 0)",
  repeatUntil: "Until bytes are received, or until Stop",
  waitFor: "Until bytes arrive; {rx} becomes them",
  log: "A line in the script output",
  stop: "Ends the simulator",
};

/** Gap between the button and the menu, and the least left to the window edge. */
const MENU_GAP = 6;
const MENU_EDGE = 8;

interface MenuPlace {
  left: number;
  top: number;
  maxHeight: number;
}

/**
 * The menu is position: fixed, placed from the button when it opens, so the
 * panel body (overflow: hidden) cannot clip it. It opens upward when it fits
 * there, otherwise downward, otherwise on the larger side with a scrollbar.
 * A window resize, or a scroll that moves the button, closes it rather than
 * leave it adrift.
 */
function AddMenu({ label, onAdd, right = false }: { label: string; onAdd: (a: Action) => void; right?: boolean }) {
  const { open, setOpen, ref } = usePopover();
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<MenuPlace | null>(null);

  useLayoutEffect(() => {
    const button = buttonRef.current;
    const menu = menuRef.current;
    if (!open || !button || !menu) {
      setPlace(null);
      return;
    }
    const r = button.getBoundingClientRect();
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    // Natural height: measured with no max-height applied (the first render has none).
    const h = menu.offsetHeight;
    const w = menu.offsetWidth;
    const above = r.top - MENU_GAP - MENU_EDGE;
    const below = vh - r.bottom - MENU_GAP - MENU_EDGE;
    const up = h <= above || (h > below && above >= below);
    const room = up ? above : below;
    const height = Math.min(h, Math.max(room, 0));
    const wanted = right ? r.right - w : r.left;
    setPlace({
      left: Math.max(MENU_EDGE, Math.min(wanted, vw - w - MENU_EDGE)),
      top: up ? r.top - MENU_GAP - height : r.bottom + MENU_GAP,
      maxHeight: height,
    });
  }, [open, right]);

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    // Scroll events are captured from anywhere on the page (the script output
    // follows new lines, the terminal scrolls); only one that moves the button,
    // i.e. of an ancestor of it (the document included), closes the menu.
    const onScroll = (e: Event) => {
      if (e.target instanceof Node && e.target.contains(buttonRef.current)) setOpen(false);
    };
    window.addEventListener("resize", close);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("resize", close);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [open, setOpen]);

  return (
    <span className="popover-anchor" ref={ref}>
      <button ref={buttonRef} className="btn tiny" onClick={() => setOpen(!open)}>
        <IconPlus size={12} />
        {label}
      </button>
      {open && (
        <div
          ref={menuRef}
          className="popover sim-add-menu"
          style={place ? { left: place.left, top: place.top, maxHeight: place.maxHeight } : { left: 0, top: 0, visibility: "hidden" }}
        >
          {ACTION_TYPES.map((type) => (
            <button
              key={type}
              className="menu-item two-line"
              onClick={() => {
                setOpen(false);
                onAdd(newAction(type));
              }}
            >
              <span>{ACTION_LABEL[type]}</span>
              <span className="menu-hint">{ACTION_HINT[type]}</span>
            </button>
          ))}
        </div>
      )}
    </span>
  );
}

const PLACEHOLDER_HINT =
  'Placeholders: {i} {j} {k} repeat numbers (from 0, {i+1} adds) · {rx} {rx[0]} {rx[-1]} {rx[1:3]} received bytes · {{ is a "{"';

interface EditorCtx {
  rule: Rule;
  index: number;
  marks: Map<string, string>;
}

function ActionEditor({ rule, index, marks }: { rule: Rule; index: number; marks: Map<string, string> }) {
  const ctx: EditorCtx = { rule, index, marks };
  const title = `Rule #${index + 1} · ${rule.trigger.kind === "start" ? "On start" : `When ${triggerText(rule.trigger)} is received`}`;
  return (
    <div className="sim-editor">
      <div className="sim-editor-head">
        <span className="sim-editor-title" title={title}>
          {title}
        </span>
        <span className="menu-hint">{PLACEHOLDER_HINT}</span>
        <span className="grow" />
        <AddMenu
          right
          label="Add action"
          onAdd={(a) => {
            rule.actions.push(a);
            changed();
          }}
        />
      </div>
      <div className="sim-actions">
        {rule.actions.length === 0 && <div className="muted sim-none">No actions: matches are only counted.</div>}
        <ActionList list={rule.actions} parent={[]} ctx={ctx} />
      </div>
    </div>
  );
}

/** The list at `parent` (indices of repeats from the top list). */
function listAt(rule: Rule, parent: number[]): Action[] {
  let list = rule.actions;
  for (const i of parent) list = (list[i] as Extract<Action, { actions: Action[] }>).actions;
  return list;
}

function ActionList({ list, parent, ctx }: { list: Action[]; parent: number[]; ctx: EditorCtx }) {
  return (
    <>
      {list.map((a, i) => (
        <ActionRow key={rowKey(a)} a={a} list={list} i={i} parent={parent} ctx={ctx} />
      ))}
    </>
  );
}

function ActionRow({ a, list, i, parent, ctx }: { a: Action; list: Action[]; i: number; parent: number[]; ctx: EditorCtx }) {
  const path = [...parent, i];
  const err = (field: string) => ctx.marks.get(fieldKey(ctx.index, path, field));
  const fieldsWithErrors = ["text", "hex", "ms", "count", "max", "pattern", "timeoutMs", "type"]
    .map((f) => err(f))
    .filter((m): m is string => !!m);
  const depth = parent.length;
  const prev = list[i - 1];

  const moveBy = (d: number) => {
    const j = i + d;
    [list[i], list[j]] = [list[j], list[i]];
    changed();
  };
  const indent = () => {
    if (!prev || !isRepeat(prev)) return;
    list.splice(i, 1);
    prev.actions.push(a);
    changed();
  };
  const outdent = () => {
    if (!parent.length) return;
    const outer = listAt(ctx.rule, parent.slice(0, -1));
    list.splice(i, 1);
    outer.splice(parent[parent.length - 1] + 1, 0, a);
    changed();
  };

  return (
    <>
      <div className={`sim-action ${isRepeat(a) ? "repeat" : ""}`} style={{ paddingLeft: 8 + depth * 22 }}>
        <span className={`sim-action-type ${err("type") ? "bad" : ""}`}>{ACTION_LABEL[a.type]}</span>
        <ActionFields a={a} err={err} />
        <span className="grow" />
        <span className="sim-action-moves">
          <button className="icon-btn" title="Move up" disabled={i === 0} onClick={() => moveBy(-1)}>
            <IconChevronUp size={14} />
          </button>
          <button className="icon-btn" title="Move down" disabled={i === list.length - 1} onClick={() => moveBy(1)}>
            <IconChevronDown size={14} />
          </button>
          <button className="icon-btn" title="Move into the repeat above" disabled={!prev || !isRepeat(prev)} onClick={indent}>
            <IconIndent size={14} />
          </button>
          <button className="icon-btn" title="Move out of this repeat" disabled={!parent.length} onClick={outdent}>
            <IconOutdent size={14} />
          </button>
          <button
            className="icon-btn"
            title="Delete"
            onClick={() => {
              list.splice(i, 1);
              changed();
            }}
          >
            <IconTrash size={14} />
          </button>
        </span>
      </div>
      {fieldsWithErrors.map((m, k) => (
        <div key={k} className="sim-error" style={{ paddingLeft: 8 + depth * 22 }}>
          {m}
        </div>
      ))}
      {isRepeat(a) && (
        <>
          <ActionList list={a.actions} parent={path} ctx={ctx} />
          <div className="sim-inside" style={{ paddingLeft: 8 + (depth + 1) * 22 }}>
            <AddMenu
              label={`Add inside${a.actions.length ? "" : " (empty: the repeat only waits its turn)"}`}
              onAdd={(x) => {
                a.actions.push(x);
                changed();
              }}
            />
          </div>
        </>
      )}
    </>
  );
}

function NumberField({
  value,
  onChange,
  error,
  min,
  max,
  placeholder,
  width = 90,
}: {
  value: number | null;
  onChange: (v: number | null) => void;
  error?: string;
  min: number;
  max: number;
  placeholder?: string;
  width?: number;
}) {
  return (
    <input
      className={`input small mono ${error ? "invalid" : ""}`}
      style={{ width }}
      type="number"
      min={min}
      max={max}
      placeholder={placeholder}
      title={error}
      value={value ?? ""}
      onChange={(e) => onChange(e.target.value === "" ? null : Number(e.target.value))}
    />
  );
}

function TextField({ value, onChange, error, placeholder }: { value: string; onChange: (v: string) => void; error?: string; placeholder: string }) {
  return (
    <input
      className={`input small mono sim-text ${error ? "invalid" : ""}`}
      value={value}
      placeholder={placeholder}
      title={error}
      spellCheck={false}
      onChange={(e) => onChange(e.target.value)}
    />
  );
}

function Unit({ children }: { children: ReactNode }) {
  return <span className="sim-unit">{children}</span>;
}

function ActionFields({ a, err }: { a: Action; err: (field: string) => string | undefined }) {
  const set = (fn: () => void) => {
    fn();
    changed();
  };
  switch (a.type) {
    case "sendText":
      return <TextField value={a.text} error={err("text")} placeholder="OK\r\n" onChange={(v) => set(() => (a.text = v))} />;
    case "log":
      return <TextField value={a.text} error={err("text")} placeholder="got {rx}" onChange={(v) => set(() => (a.text = v))} />;
    case "sendHex":
      return <TextField value={a.hex} error={err("hex")} placeholder="06   or   01 {i} {rx[2]}" onChange={(v) => set(() => (a.hex = v))} />;
    case "sleep":
      return (
        <>
          <NumberField value={a.ms} error={err("ms")} min={LIMITS.sleepMs[0]} max={LIMITS.sleepMs[1]} onChange={(v) => set(() => (a.ms = v))} />
          <Unit>ms</Unit>
        </>
      );
    case "repeat":
      return (
        <>
          <NumberField value={a.count} error={err("count")} min={LIMITS.count[0]} max={LIMITS.count[1]} onChange={(v) => set(() => (a.count = v))} />
          <Unit>times</Unit>
        </>
      );
    case "repeatUntil":
      return (
        <>
          <select
            className="input small sim-until"
            value={a.until}
            onChange={(e) => set(() => (a.until = e.target.value as "received" | "stopped"))}
          >
            <option value="received">received</option>
            <option value="stopped">stopped</option>
          </select>
          {a.until === "received" && <PatternFields value={a.pattern} kinds={PATTERN_KINDS} error={err("pattern")} onChange={changed} />}
          <Unit>at most</Unit>
          <NumberField
            value={a.max}
            error={err("max")}
            min={LIMITS.count[0]}
            max={LIMITS.count[1]}
            placeholder="no limit"
            onChange={(v) => set(() => (a.max = v))}
          />
          <Unit>times</Unit>
        </>
      );
    case "waitFor":
      return (
        <>
          <PatternFields value={a.pattern as Pattern} kinds={PATTERN_KINDS} error={err("pattern")} onChange={changed} />
          <Unit>timeout</Unit>
          <NumberField
            value={a.timeoutMs}
            error={err("timeoutMs")}
            min={LIMITS.timeoutMs[0]}
            max={LIMITS.timeoutMs[1]}
            onChange={(v) => set(() => (a.timeoutMs = v))}
          />
          <Unit>ms (0: none)</Unit>
        </>
      );
    case "stop":
      return <Unit>Ends the simulator</Unit>;
  }
}
