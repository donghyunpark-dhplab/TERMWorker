// Simulator rule sets (`.twsim`, docs/SIMULATOR.md): the file format, checking,
// and the JavaScript the rule table turns into. The code runs on the script
// engine (`tab.simulator()` in src-tauri/src/script/prelude.js) and is the same
// code "Export as script…" saves.
//
// No imports: scripts/dev/simgen-test.mts runs this file under Node to check the
// generator and to write the fixtures the Rust tests run.

export type PatternKind = "text" | "char" | "hex" | "byte";
export type TriggerKind = PatternKind | "start";

export interface Pattern {
  kind: PatternKind;
  value: string;
}

export interface Trigger {
  kind: TriggerKind;
  value: string;
}

export type Action =
  | { type: "sendText"; text: string }
  | { type: "sendHex"; hex: string }
  | { type: "sleep"; ms: number | null }
  | { type: "repeat"; count: number | null; actions: Action[] }
  | { type: "repeatUntil"; until: "received" | "stopped"; pattern: Pattern; max: number | null; actions: Action[] }
  | { type: "waitFor"; pattern: Pattern; timeoutMs: number | null }
  | { type: "log"; text: string }
  | { type: "stop" };

export type ActionType = Action["type"];
export type Repeat = Extract<Action, { type: "repeat" | "repeatUntil" }>;

export interface Rule {
  enabled: boolean;
  trigger: Trigger;
  ifRunning: "ignore" | "queue";
  actions: Action[];
}

export interface SimFile {
  version: 1;
  /** Log matches and sent bytes to the output panel. */
  log: boolean;
  rules: Rule[];
}

export const LIMITS = {
  sleepMs: [0, 86_400_000],
  count: [1, 1_000_000],
  timeoutMs: [0, 86_400_000],
} as const;
/** Repeats nest this deep at most: {i}, {j}, {k}. */
export const MAX_DEPTH = 3;
const LOOP_VARS = ["i", "j", "k"] as const;

export const TRIGGER_LABEL: Record<TriggerKind, string> = {
  text: "Text",
  char: "Char",
  hex: "Hex bytes",
  byte: "Hex byte",
  start: "On start",
};

export const ACTION_LABEL: Record<ActionType, string> = {
  sendText: "Send text",
  sendHex: "Send hex",
  sleep: "Sleep",
  repeat: "Repeat N times",
  repeatUntil: "Repeat until",
  waitFor: "Wait for",
  log: "Log",
  stop: "Stop simulator",
};

export const CONTROL_CHARS: Record<string, number> = {
  NUL: 0x00, SOH: 0x01, STX: 0x02, ETX: 0x03, EOT: 0x04, ENQ: 0x05, ACK: 0x06, BEL: 0x07,
  BS: 0x08, TAB: 0x09, LF: 0x0a, CR: 0x0d, DLE: 0x10, DC1: 0x11, XON: 0x11, DC3: 0x13,
  XOFF: 0x13, NAK: 0x15, SYN: 0x16, ETB: 0x17, CAN: 0x18, ESC: 0x1b, DEL: 0x7f,
};
const CONTROL_NAME: Record<number, string> = {};
for (const [name, code] of Object.entries(CONTROL_CHARS)) CONTROL_NAME[code] ??= name;

// ------------------------------------------------------------------ new things

export function newFile(): SimFile {
  return { version: 1, log: true, rules: [] };
}

export function newRule(): Rule {
  return { enabled: true, trigger: { kind: "text", value: "" }, ifRunning: "ignore", actions: [] };
}

export function newAction(type: ActionType): Action {
  switch (type) {
    case "sendText":
      return { type, text: "" };
    case "sendHex":
      return { type, hex: "" };
    case "sleep":
      return { type, ms: 100 };
    case "repeat":
      return { type, count: 10, actions: [] };
    case "repeatUntil":
      return { type, until: "received", pattern: { kind: "text", value: "" }, max: null, actions: [] };
    case "waitFor":
      return { type, pattern: { kind: "text", value: "" }, timeoutMs: 1000 };
    case "log":
      return { type, text: "" };
    case "stop":
      return { type };
  }
}

export const isRepeat = (a: Action): a is Repeat => a.type === "repeat" || a.type === "repeatUntil";

// ------------------------------------------------------------------ the file

const str = (v: unknown, d = "") => (typeof v === "string" ? v : d);
const num = (v: unknown, d: number | null): number | null =>
  v === null ? null : typeof v === "number" && Number.isFinite(v) ? v : d;
const PATTERN_KINDS: PatternKind[] = ["text", "char", "hex", "byte"];

function readPattern(v: unknown): Pattern {
  const o = (v ?? {}) as Record<string, unknown>;
  const kind = PATTERN_KINDS.includes(o.kind as PatternKind) ? (o.kind as PatternKind) : "text";
  return { kind, value: str(o.value) };
}

function readAction(v: unknown, where: string): Action {
  const o = (v ?? {}) as Record<string, unknown>;
  const list = (x: unknown) => (Array.isArray(x) ? x.map((a, i) => readAction(a, `${where}.${i + 1}`)) : []);
  switch (o.type) {
    case "sendText":
      return { type: "sendText", text: str(o.text) };
    case "sendHex":
      return { type: "sendHex", hex: str(o.hex) };
    case "sleep":
      return { type: "sleep", ms: num(o.ms, 0) };
    case "repeat":
      return { type: "repeat", count: num(o.count, 1), actions: list(o.actions) };
    case "repeatUntil":
      return {
        type: "repeatUntil",
        until: o.until === "stopped" ? "stopped" : "received",
        pattern: readPattern(o.pattern),
        max: num(o.max, null),
        actions: list(o.actions),
      };
    case "waitFor":
      return { type: "waitFor", pattern: readPattern(o.pattern), timeoutMs: num(o.timeoutMs, 1000) };
    case "log":
      return { type: "log", text: str(o.text) };
    case "stop":
      return { type: "stop" };
    default:
      throw new Error(`Action ${where}: unknown type ${JSON.stringify(o.type)}`);
  }
}

/** A `.twsim` file's text → rules. Throws an Error that says what is wrong. */
export function parseSimFile(text: string): SimFile {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch (e) {
    throw new Error(`Not a simulator file (JSON): ${e instanceof Error ? e.message : String(e)}`);
  }
  const o = (data ?? {}) as Record<string, unknown>;
  if (typeof o !== "object" || !Array.isArray(o.rules)) throw new Error("Not a simulator file: no \"rules\" list");
  if (o.version !== 1) throw new Error(`Simulator file version ${JSON.stringify(o.version)} is not supported (this TermWorker reads version 1)`);
  return {
    version: 1,
    log: o.log !== false,
    rules: o.rules.map((r: unknown, i: number) => {
      const x = (r ?? {}) as Record<string, unknown>;
      const t = (x.trigger ?? {}) as Record<string, unknown>;
      const kind = [...PATTERN_KINDS, "start"].includes(t.kind as string) ? (t.kind as TriggerKind) : "text";
      return {
        enabled: x.enabled !== false,
        trigger: { kind, value: kind === "start" ? "" : str(t.value) },
        ifRunning: x.ifRunning === "queue" ? "queue" : "ignore",
        actions: Array.isArray(x.actions) ? x.actions.map((a, j) => readAction(a, `#${i + 1}.${j + 1}`)) : [],
      };
    }),
  };
}

function cleanPattern(p: Pattern): Pattern {
  return { kind: p.kind, value: p.value };
}

function cleanAction(a: Action): Action {
  switch (a.type) {
    case "sendText":
      return { type: a.type, text: a.text };
    case "sendHex":
      return { type: a.type, hex: a.hex };
    case "sleep":
      return { type: a.type, ms: a.ms };
    case "repeat":
      return { type: a.type, count: a.count, actions: a.actions.map(cleanAction) };
    case "repeatUntil":
      return { type: a.type, until: a.until, pattern: cleanPattern(a.pattern), max: a.max, actions: a.actions.map(cleanAction) };
    case "waitFor":
      return { type: a.type, pattern: cleanPattern(a.pattern), timeoutMs: a.timeoutMs };
    case "log":
      return { type: a.type, text: a.text };
    case "stop":
      return { type: a.type };
  }
}

/** Rules → the `.twsim` text: JSON, indented. */
export function serializeSimFile(f: SimFile): string {
  const clean: SimFile = {
    version: 1,
    log: f.log,
    rules: f.rules.map((r) => ({
      enabled: r.enabled,
      trigger: r.trigger.kind === "start" ? { kind: "start", value: "" } : { kind: r.trigger.kind, value: r.trigger.value },
      ifRunning: r.ifRunning,
      actions: r.actions.map(cleanAction),
    })),
  };
  return `${JSON.stringify(clean, null, 2)}\n`;
}

// ------------------------------------------------------------------ text, hex and placeholders

/** One piece of a text or hex field. */
export type Part =
  | { t: "str"; s: string }
  | { t: "byte"; b: number }
  | { t: "loop"; depth: number; add: number }
  | { t: "rx" }
  | { t: "rxAt"; n: number }
  | { t: "rxSlice"; a: number | null; b: number | null };

type Parsed<T> = { ok: T } | { err: string };

/** `{i+1}`, `{rx[2]}`, `{rx[-3:]}` (without the braces). */
function parsePlaceholder(body: string): Parsed<Part> {
  const b = body.replace(/\s+/g, "");
  let m = /^([ijk])(?:([+-])(\d{1,9}))?$/.exec(b);
  if (m) {
    const add = m[2] ? Number(m[3]) * (m[2] === "-" ? -1 : 1) : 0;
    return { ok: { t: "loop", depth: LOOP_VARS.indexOf(m[1] as "i"), add } };
  }
  if (b === "rx") return { ok: { t: "rx" } };
  m = /^rx\[(-?\d{1,9})\]$/.exec(b);
  if (m) return { ok: { t: "rxAt", n: Number(m[1]) } };
  m = /^rx\[(-?\d{1,9})?:(-?\d{1,9})?\]$/.exec(b);
  if (m) return { ok: { t: "rxSlice", a: m[1] === undefined ? null : Number(m[1]), b: m[2] === undefined ? null : Number(m[2]) } };
  return { err: `Unknown placeholder {${body}}. Use {i}, {i+1}, {j}, {k}, {rx}, {rx[0]}, {rx[-1]} or {rx[1:3]} (write {{ for a "{")` };
}

/**
 * Text with escapes (\r \n \t \0 \xNN \\) and, when `placeholders`, {…} placeholders.
 * \xNN is the byte NN; other characters are UTF-8.
 */
export function parseText(text: string, placeholders: boolean): Parsed<Part[]> {
  const parts: Part[] = [];
  let s = "";
  const flush = () => {
    if (s) parts.push({ t: "str", s });
    s = "";
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "\\") {
      const n = text[i + 1];
      if (n === undefined) return { err: "A \\ at the end: write \\\\ for a backslash" };
      i++;
      if (n === "r") s += "\r";
      else if (n === "n") s += "\n";
      else if (n === "t") s += "\t";
      else if (n === "0") s += "\0";
      else if (n === "\\") s += "\\";
      else if (n === "x") {
        const h = text.slice(i + 1, i + 3);
        if (!/^[0-9a-fA-F]{2}$/.test(h)) return { err: "\\x needs two hex digits, e.g. \\x1B" };
        const b = parseInt(h, 16);
        i += 2;
        if (b < 0x80) s += String.fromCharCode(b);
        else {
          flush();
          parts.push({ t: "byte", b });
        }
      } else return { err: `Unknown escape \\${n}. Use \\r \\n \\t \\0 \\xNN or \\\\` };
    } else if (c === "{" && placeholders) {
      if (text[i + 1] === "{") {
        s += "{";
        i++;
        continue;
      }
      const end = text.indexOf("}", i);
      if (end < 0) return { err: 'A "{" without "}": write {{ for a "{"' };
      const p = parsePlaceholder(text.slice(i + 1, end));
      if ("err" in p) return p;
      flush();
      parts.push(p.ok);
      i = end;
    } else s += c;
  }
  flush();
  return { ok: parts };
}

/** Send hex: `01 {i} {rx[2]} 0x0D,0A` → parts (each str part is never used here: bytes are `byte`). */
export function parseSendHex(text: string): Parsed<Part[]> {
  const parts: Part[] = [];
  const re = /\{([^{}]*)\}|([^\s,;{}]+)|([{}])/g;
  for (let m; (m = re.exec(text)); ) {
    if (m[1] !== undefined) {
      const p = parsePlaceholder(m[1]);
      if ("err" in p) return p;
      parts.push(p.ok);
    } else if (m[3] !== undefined) {
      return { err: `A "${m[3]}" without its pair` };
    } else {
      const tok = m[2].replace(/^0x/i, "");
      if (tok === "??") return { err: "?? (any byte) only works in patterns, not in what is sent" };
      if (!/^[0-9a-fA-F]+$/.test(tok) || tok.length % 2) return { err: `"${m[2]}" is not hex bytes, e.g. 01 0A FF` };
      for (let i = 0; i < tok.length; i += 2) parts.push({ t: "byte", b: parseInt(tok.slice(i, i + 2), 16) });
    }
  }
  if (!parts.length) return { err: "Enter the bytes to send, e.g. 06 or 01 {i} {rx[2]}" };
  return { ok: parts };
}

/** Hex bytes pattern `AA 55 ?? 01` → bytes, null for ??. */
function parseHexPattern(text: string): Parsed<(number | null)[]> {
  const cleaned = text.replace(/0x/gi, " ").replace(/[,;:_-]/g, " ").trim();
  if (!cleaned) return { err: "Enter hex bytes, e.g. AA 55 ?? 01 (?? is any byte)" };
  const out: (number | null)[] = [];
  for (const g of cleaned.split(/\s+/)) {
    if (g.length % 2 || !/^(?:[0-9a-fA-F]{2}|\?\?)+$/.test(g)) return { err: `"${g}" is not hex bytes (?? is any byte)` };
    for (let i = 0; i < g.length; i += 2) {
      const pair = g.slice(i, i + 2);
      out.push(pair === "??" ? null : parseInt(pair, 16));
    }
  }
  return { ok: out };
}

const utf8 = (s: string) => Array.from(new TextEncoder().encode(s));

function textBytes(parts: Part[]): number[] {
  const out: number[] = [];
  for (const p of parts) {
    if (p.t === "str") out.push(...utf8(p.s));
    else if (p.t === "byte") out.push(p.b);
  }
  return out;
}

/** A pattern → its bytes (null: any byte), or what is wrong with it. */
export function patternBytes(p: Pattern): Parsed<(number | null)[]> {
  switch (p.kind) {
    case "text": {
      if (!p.value) return { err: "Enter the text to match, e.g. AT\\r" };
      const parts = parseText(p.value, false);
      if ("err" in parts) return parts;
      return { ok: textBytes(parts.ok) };
    }
    case "char": {
      const chars = Array.from(p.value);
      if (chars.length === 1) return { ok: utf8(chars[0]) };
      const code = CONTROL_CHARS[p.value.trim().toUpperCase()];
      if (code !== undefined) return { ok: [code] };
      return { err: "One character, or a control character name: ACK, NAK, ENQ, STX, ETX, CR, LF, ESC…" };
    }
    case "hex":
      return parseHexPattern(p.value);
    case "byte": {
      const m = /^\s*(?:0x)?([0-9a-fA-F]{1,2})\s*$/i.exec(p.value);
      if (!m) return { err: "One byte in hex, e.g. 05 or 0x05" };
      return { ok: [parseInt(m[1], 16)] };
    }
  }
}

// ------------------------------------------------------------------ checking

/** Where a problem is: `rule` (0-based), action `path` (indices from the top list), `field`. */
export interface Problem {
  rule: number;
  path: number[] | null;
  field: string;
  message: string;
}

/** Key of a field in the map `problems()` returns. */
export const fieldKey = (rule: number, path: number[] | null, field: string) =>
  `${rule}/${path ? path.join(".") : "-"}/${field}`;

/** Length of {rx} where an action runs: a number, or unknown (a Wait for in a loop). */
type RxLen = number | "unknown";

function checkNumber(v: number | null, [min, max]: readonly [number, number], what: string, optional = false): string | null {
  if (v === null || v === undefined || Number.isNaN(v)) return optional ? null : `Enter ${what}`;
  if (!Number.isInteger(v)) return `${what[0].toUpperCase()}${what.slice(1)} is a whole number`;
  if (v < min || v > max) return `Between ${min.toLocaleString("en-US")} and ${max.toLocaleString("en-US")}`;
  return null;
}

function checkParts(parts: Part[], depth: number, rx: RxLen): string | null {
  for (const p of parts) {
    if (p.t === "loop" && p.depth >= depth) {
      const name = LOOP_VARS[p.depth];
      return depth === 0
        ? `{${name}} is the repeat number: use it inside a Repeat`
        : `{${name}} needs ${p.depth + 1} nested repeats here (there ${depth === 1 ? "is 1" : `are ${depth}`})`;
    }
    if (p.t === "rx" || p.t === "rxAt" || p.t === "rxSlice") {
      if (rx === 0) return "Nothing has been received here (On start): {rx} is empty. Add a Wait for first";
      if (p.t === "rxAt" && rx !== "unknown") {
        const i = p.n < 0 ? rx + p.n : p.n;
        if (i < 0 || i >= rx) return `{rx[${p.n}]} is out of range: rx has ${rx} byte${rx === 1 ? "" : "s"} here (0 to ${rx - 1}, or -1 to -${rx})`;
      }
    }
  }
  return null;
}

/** Every problem of the rules, enabled or not. */
export function check(f: SimFile): Problem[] {
  const out: Problem[] = [];
  f.rules.forEach((rule, r) => {
    const add = (path: number[] | null, field: string, message: string | null) => {
      if (message) out.push({ rule: r, path, field, message });
    };
    // On start: nothing received yet. A bad pattern: unknown (its own problem is enough).
    let rx: RxLen = 0;
    if (rule.trigger.kind !== "start") {
      const p = patternBytes(rule.trigger as Pattern);
      if ("err" in p) add(null, "trigger", p.err);
      rx = "err" in p ? "unknown" : p.ok.length;
    }
    walk(rule.actions, [], 0, rx, add);
  });
  return out;
}

type Add = (path: number[] | null, field: string, message: string | null) => void;
const ignore: Add = () => {};

/** Checks `list`; returns the length of {rx} after it. */
function walk(list: Action[], at: number[], depth: number, rx: RxLen, add: Add): RxLen {
  list.forEach((a, i) => {
    const path = [...at, i];
    switch (a.type) {
      case "sendText":
      case "log": {
        if (!a.text) {
          add(path, "text", a.type === "log" ? "Enter a message" : "Enter the text to send, e.g. OK\\r\\n");
          break;
        }
        const parts = parseText(a.text, true);
        add(path, "text", "err" in parts ? parts.err : checkParts(parts.ok, depth, rx));
        break;
      }
      case "sendHex": {
        const parts = parseSendHex(a.hex);
        add(path, "hex", "err" in parts ? parts.err : checkParts(parts.ok, depth, rx));
        break;
      }
      case "sleep":
        add(path, "ms", checkNumber(a.ms, LIMITS.sleepMs, "a time in ms"));
        break;
      case "waitFor": {
        const p = patternBytes(a.pattern);
        add(path, "pattern", "err" in p ? p.err : null);
        add(path, "timeoutMs", checkNumber(a.timeoutMs, LIMITS.timeoutMs, "a timeout in ms (0: no limit)"));
        rx = "err" in p ? "unknown" : p.ok.length;
        break;
      }
      case "repeat":
      case "repeatUntil": {
        if (depth >= MAX_DEPTH) add(path, "type", `Repeats nest at most ${MAX_DEPTH} deep ({i}, {j}, {k})`);
        if (a.type === "repeat") add(path, "count", checkNumber(a.count, LIMITS.count, "how many times"));
        else {
          if (a.until === "received") {
            const p = patternBytes(a.pattern);
            add(path, "pattern", "err" in p ? p.err : null);
          }
          add(path, "max", checkNumber(a.max, LIMITS.count, "at most how many times", true));
        }
        // A Wait for inside changes {rx} for the turns after the first.
        const probe = walk(a.actions, path, depth + 1, rx, ignore);
        const entry: RxLen = probe === rx ? rx : "unknown";
        const end = walk(a.actions, path, depth + 1, entry, add);
        // Repeat N runs at least once; Repeat until may not run at all.
        rx = a.type === "repeat" ? end : end === rx ? rx : "unknown";
        break;
      }
      case "stop":
        break;
    }
  });
  return rx;
}

/** Problems by field key, for marking fields. */
export function problemMap(problems: Problem[]): Map<string, string> {
  const m = new Map<string, string>();
  for (const p of problems) {
    const k = fieldKey(p.rule, p.path, p.field);
    if (!m.has(k)) m.set(k, p.message);
  }
  return m;
}

/** Problems that keep the simulator from starting: those of enabled rules. */
export function blocking(f: SimFile, problems: Problem[]): Problem[] {
  return problems.filter((p) => f.rules[p.rule]?.enabled);
}

// ------------------------------------------------------------------ summaries (the Do column)

export function triggerText(t: Trigger): string {
  if (t.kind === "start") return "On start";
  if (t.kind === "text") return `"${t.value}"`;
  if (t.kind === "hex" || t.kind === "byte") return normalizeHex(t.value);
  return t.value.length === 1 ? `'${t.value}'` : t.value.trim().toUpperCase();
}

function normalizeHex(v: string): string {
  const p = parseHexPattern(v);
  if ("err" in p) return v.trim();
  return p.ok.map((b) => (b === null ? "??" : hex2(b))).join(" ");
}

const hex2 = (b: number) => b.toString(16).toUpperCase().padStart(2, "0");

const plural = (n: number | null, one: string) => `${n ?? "?"} ${one}${n === 1 ? "" : "s"}`;

export function actionText(a: Action): string {
  switch (a.type) {
    case "sendText":
      return `Send "${a.text}"`;
    case "sendHex":
      return `Send ${a.hex.trim()}`;
    case "sleep":
      return `Sleep ${a.ms ?? "?"} ms`;
    case "repeat":
      return `Repeat ${a.count ?? "?"}× [${summary(a.actions)}]`;
    case "repeatUntil": {
      const max = a.max ? `, max ${a.max}` : "";
      const cond = a.until === "stopped" ? "stopped" : `${triggerText(a.pattern)} received`;
      return `Repeat until ${cond}${max} [${summary(a.actions)}]`;
    }
    case "waitFor":
      return `Wait for ${triggerText(a.pattern)}${a.timeoutMs ? ` (${a.timeoutMs} ms)` : ""}`;
    case "log":
      return `Log "${a.text}"`;
    case "stop":
      return "Stop simulator";
  }
}

/** One line: what the rule does. */
export function summary(actions: Action[]): string {
  if (!actions.length) return "Nothing";
  return actions.map(actionText).join(" · ");
}

export function countActions(actions: Action[]): number {
  return actions.reduce((n, a) => n + 1 + (isRepeat(a) ? countActions(a.actions) : 0), 0);
}

// ------------------------------------------------------------------ JavaScript

/** A string literal; control characters as \xNN. */
const js = (s: string) =>
  JSON.stringify(s)
    .replace(/[\u007f-\u009f\u2028\u2029]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`)
    .replace(/(\\\\)|\\u00([0-9a-f]{2})/g, (_all, bs: string | undefined, h: string) => bs ?? `\\x${h.toUpperCase()}`);
/** Text that goes into a // comment. */
const comment = (s: string) => s.replace(/[\r\n\u2028\u2029]/g, " ");

/** JavaScript for a (checked) pattern. */
function patternJs(p: Pattern): string {
  switch (p.kind) {
    case "text": {
      const parts = parseText(p.value, false);
      if ("err" in parts) throw new Error(parts.err);
      if (parts.ok.every((x) => x.t === "str")) return js(parts.ok.map((x) => (x as { s: string }).s).join(""));
      return `[${textBytes(parts.ok).map((b) => `0x${hex2(b)}`).join(", ")}]`;
    }
    case "char": {
      const bytes = patternBytes(p);
      if ("err" in bytes) throw new Error(bytes.err);
      const chars = Array.from(p.value);
      const code = bytes.ok[0] as number;
      if (bytes.ok.length === 1 && (code < 0x20 || code === 0x7f)) return `0x${hex2(code)} /* ${CONTROL_NAME[code] ?? "control"} */`;
      return js(chars.length === 1 ? chars[0] : String.fromCharCode(code));
    }
    case "hex":
      return `sim.hex(${js(normalizeHex(p.value))})`;
    case "byte": {
      const b = patternBytes(p);
      if ("err" in b) throw new Error(b.err);
      return `0x${hex2(b.ok[0] as number)}`;
    }
  }
}

function loopJs(p: { depth: number; add: number }): string {
  const v = LOOP_VARS[p.depth];
  return p.add === 0 ? v : `${v} ${p.add < 0 ? "-" : "+"} ${Math.abs(p.add)}`;
}

function rxJs(p: Part): string {
  if (p.t === "rx") return "rx";
  if (p.t === "rxAt") return `sim.at(rx, ${p.n})`;
  if (p.t === "rxSlice") return p.b === null ? `rx.slice(${p.a ?? 0})` : `rx.slice(${p.a ?? 0}, ${p.b})`;
  throw new Error("not rx");
}

const usesRx = (parts: Part[]) => parts.some((p) => p.t === "rx" || p.t === "rxAt" || p.t === "rxSlice");

/** What a Send text sends: a string literal when nothing varies. */
function sendTextJs(parts: Part[]): string {
  if (parts.length === 1 && parts[0].t === "str") return js(parts[0].s);
  const items = parts.map((p) =>
    p.t === "str" ? js(p.s) : p.t === "byte" ? `0x${hex2(p.b)}` : p.t === "loop" ? `String(${loopJs(p)})` : rxJs(p),
  );
  return `sim.cat(${items.join(", ")})`;
}

function sendHexJs(parts: Part[]): string {
  if (parts.every((p) => p.t === "byte")) return `[${parts.map((p) => `0x${hex2((p as { b: number }).b)}`).join(", ")}]`;
  const items = parts.map((p) => (p.t === "byte" ? `0x${hex2(p.b)}` : p.t === "loop" ? loopJs(p) : rxJs(p)));
  return `sim.cat(${items.join(", ")})`;
}

/** Log: numbers in decimal, received bytes in hex. */
function logJs(parts: Part[]): string {
  const items = parts.map((p) => {
    if (p.t === "str") return js(p.s);
    if (p.t === "byte") return js(String.fromCharCode(p.b));
    if (p.t === "loop") return `String(${loopJs(p)})`;
    if (p.t === "rxAt") return `hex([${rxJs(p)}])`;
    return `hex(${rxJs(p)})`;
  });
  return items.join(" + ");
}

function partsOf(text: string, placeholders = true): Part[] {
  const p = parseText(text, placeholders);
  if ("err" in p) throw new Error(p.err);
  return p.ok;
}

function hexPartsOf(text: string): Part[] {
  const p = parseSendHex(text);
  if ("err" in p) throw new Error(p.err);
  return p.ok;
}

/** Does any action use {rx}? */
function needsRx(list: Action[]): boolean {
  return list.some((a) => {
    if (a.type === "sendText" || a.type === "log") return usesRx(partsOf(a.text));
    if (a.type === "sendHex") return usesRx(hexPartsOf(a.hex));
    if (isRepeat(a)) return needsRx(a.actions);
    return false;
  });
}

const hasWait = (list: Action[]): boolean => list.some((a) => a.type === "waitFor" || (isRepeat(a) && hasWait(a.actions)));

class Lines {
  out: string[] = [];
  push(indent: number, line: string) {
    this.out.push(line ? `${"  ".repeat(indent)}${line}` : "");
  }
}

function emit(list: Action[], out: Lines, indent: number, depth: number, ctx: { rx: boolean; latches: number }) {
  for (const a of list) {
    switch (a.type) {
      case "sendText":
        out.push(indent, `m.send(${sendTextJs(partsOf(a.text))});`);
        break;
      case "sendHex":
        out.push(indent, `m.send(${sendHexJs(hexPartsOf(a.hex))});`);
        break;
      case "sleep":
        out.push(indent, `await sim.sleep(${a.ms});`);
        break;
      case "log":
        out.push(indent, `m.log(${logJs(partsOf(a.text))});`);
        break;
      case "stop":
        out.push(indent, "sim.stop();");
        out.push(indent, "return;");
        break;
      case "waitFor": {
        const opts = a.timeoutMs ? `, { timeout: ${a.timeoutMs} }` : "";
        out.push(indent, `${ctx.rx ? "rx = " : ""}await sim.waitFor(${patternJs(a.pattern)}${opts});`);
        break;
      }
      case "repeat":
      case "repeatUntil": {
        const v = LOOP_VARS[depth];
        let latch: string | null = null;
        let cond: string;
        if (a.type === "repeat") {
          out.push(indent, `// Repeat ${plural(a.count, "time")}`);
          cond = `${v} < ${a.count}`;
        } else {
          const max = a.max ? ` (at most ${plural(a.max, "time")})` : "";
          if (a.until === "received") {
            latch = `until${++ctx.latches}`;
            out.push(indent, `// Repeat until ${comment(triggerText(a.pattern))} is received${max}`);
            out.push(indent, `const ${latch} = sim.latch(${patternJs(a.pattern)});`);
            cond = `!${latch}.hit`;
          } else {
            out.push(indent, `// Repeat until the simulator is stopped${max}`);
            cond = "sim.running";
          }
          if (a.max) cond += ` && ${v} < ${a.max}`;
        }
        out.push(indent, `for (let ${v} = 0; ${cond}; ${v}++) {`);
        emit(a.actions, out, indent + 1, depth + 1, ctx);
        out.push(indent + 1, "await sim.yield();");
        out.push(indent, "}");
        if (latch) out.push(indent, `${latch}.cancel();`);
        break;
      }
    }
  }
}

/**
 * The rules as a script: what Start runs and Export as script… saves.
 * The rules must be free of problems (`check`); throws otherwise.
 */
export function generate(f: SimFile, name: string): string {
  const problems = blocking(f, check(f));
  if (problems.length) throw new Error(`Rule #${problems[0].rule + 1}: ${problems[0].message}`);
  const out = new Lines();
  out.push(0, '/// <reference path="termworker.d.ts" />');
  out.push(0, `// ${comment(name)}`);
  out.push(0, "// Made by TermWorker from a simulator rule table. Rules are tried from the top;");
  out.push(0, "// only the first rule that matches the end of the received bytes runs, and the");
  out.push(0, "// bytes it matched are used up. Repeats yield once per turn so that other rules");
  out.push(0, "// and Stop keep working.");
  out.push(0, "");
  out.push(0, 'if (!tab) throw new Error("Run this from the tab of the port to simulate a device on");');
  out.push(0, `const sim = tab.simulator({ log: ${f.log} });`);
  let auto = 0;
  f.rules.forEach((rule, r) => {
    const n = r + 1;
    const t = rule.trigger;
    out.push(0, "");
    const when = t.kind === "start" ? "On start" : `When received ${comment(triggerText(t))} (${TRIGGER_LABEL[t.kind]})`;
    if (!rule.enabled) {
      out.push(0, `// #${n}  (disabled) ${when}: ${comment(summary(rule.actions))}`);
      return;
    }
    out.push(0, `// #${n}  ${when}${rule.ifRunning === "queue" ? "; if still running: queue" : ""}`);
    const opts: string[] = [];
    if (rule.ifRunning === "queue") opts.push('ifRunning: "queue"');
    if (n !== auto + 1) opts.push(`rule: ${n}`);
    auto = n;
    const head = t.kind === "start" ? "sim.onStart(" : `sim.on(${patternJs(t as Pattern)}, `;
    const ctx = { rx: needsRx(rule.actions), latches: 0 };
    out.push(0, `${head}async (m) => {`);
    if (ctx.rx) out.push(1, `${hasWait(rule.actions) ? "let" : "const"} rx = m.bytes;`);
    if (!rule.actions.length) out.push(1, "// nothing to do: the match is only counted");
    emit(rule.actions, out, 1, 0, ctx);
    out.push(0, `}${opts.length ? `, { ${opts.join(", ")} }` : ""});`);
  });
  out.push(0, "");
  out.push(0, "await sim.run();");
  return `${out.out.join("\n")}\n`;
}
