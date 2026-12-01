// The Simulator panel's state: one rule set per tab, its file, and its run.
// The rules run as a script (src/lib/simulator.ts makes the code), so running,
// Stop and the output go through the script host like any other script.

import { ask, message, open, save } from "@tauri-apps/plugin-dialog";

import type { TermSession } from "../terminal/TermSession";
import { api } from "./api";
import { scripts } from "./script";
import { blocking, check, generate, newFile, parseSimFile, serializeSimFile, type Problem, type SimFile } from "./simulator";

const RECENT_KEY = "termworker.recentSims";
const MAX_RECENT = 8;
const FILTER = [{ name: "TermWorker simulator", extensions: ["twsim"] }];

export interface SimTab {
  file: SimFile;
  /** Where the rules were opened from or saved to. */
  path: string | null;
  /** The file as last opened or saved: unsaved changes differ from it. */
  saved: string;
  /** Index of the rule whose actions are being edited. */
  selected: number | null;
  /** The script run, while it runs (and after, for its hit counts). */
  run: number | null;
  running: boolean;
  /** The rules as they were when the run started: a change needs a restart. */
  started: string | null;
  /** Hits by rule number, of the current or last run. */
  hits: Map<number, number>;
  panelOpen: boolean;
}

export const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const dirName = (p: string) => p.slice(0, Math.max(0, p.length - baseName(p).length - 1)) || null;

function loadRecent(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((p) => typeof p === "string").slice(0, MAX_RECENT) : [];
  } catch {
    return [];
  }
}

class SimStore {
  private tabs = new Map<string, SimTab>();
  recent: string[] = loadRecent();
  private listeners = new Set<() => void>();
  private snapshot = 0;
  private hooked = false;

  subscribe = (fn: () => void) => {
    this.hook();
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };
  getSnapshot = () => this.snapshot;

  /** After any change to a tab's state (rules are edited in place). */
  changed() {
    this.snapshot++;
    this.listeners.forEach((fn) => fn());
  }

  /** Follows the runs: whether they still go, and their hit counts. */
  private hook() {
    if (this.hooked) return;
    this.hooked = true;
    scripts.subscribe(() => {
      let any = false;
      for (const t of this.tabs.values()) {
        // Not listed yet (its first event is on the way) or cleared from the output: no news.
        const r = t.run === null ? undefined : scripts.runs.find((x) => x.run === t.run);
        if (r && r.running !== t.running) {
          t.running = r.running;
          any = true;
        }
      }
      if (any) this.changed();
    });
    scripts.onNotify((run, kind, data) => {
      if (kind !== "sim") return;
      const t = [...this.tabs.values()].find((x) => x.run === run);
      const d = data as { hits?: { rule: number; hits: number }[] };
      if (!t || !Array.isArray(d?.hits)) return;
      t.hits = new Map(d.hits.map((h) => [h.rule, h.hits]));
      this.changed();
    });
  }

  peek(tabId: string): SimTab | undefined {
    return this.tabs.get(tabId);
  }

  get(tabId: string): SimTab {
    let t = this.tabs.get(tabId);
    if (!t) {
      const file = newFile();
      t = {
        file,
        path: null,
        saved: serializeSimFile(file),
        selected: null,
        run: null,
        running: false,
        started: null,
        hits: new Map(),
        panelOpen: false,
      };
      this.tabs.set(tabId, t);
    }
    return t;
  }

  setPanel(tabId: string, open: boolean) {
    this.get(tabId).panelOpen = open;
    this.changed();
  }

  dirty(t: SimTab) {
    return serializeSimFile(t.file) !== t.saved;
  }

  /** Edited since Start: the running rules are not these any more. */
  stale(t: SimTab) {
    return t.running && t.started !== null && serializeSimFile(t.file) !== t.started;
  }

  title(t: SimTab) {
    return t.path ? baseName(t.path) : "Untitled";
  }

  problems(t: SimTab): Problem[] {
    return check(t.file);
  }

  /** Why Start is not possible, or null. */
  cannotStart(t: SimTab, tab: TermSession): string | null {
    const p = blocking(t.file, check(t.file));
    if (p.length) return `${p.length === 1 ? "A rule has a problem" : `${p.length} problems`}: fix the fields marked in red`;
    if (!t.file.rules.some((r) => r.enabled)) return "Add a rule first";
    if (tab.state !== "connected") return "The tab is not connected";
    return null;
  }

  // ---- running

  async start(tab: TermSession) {
    const t = this.get(tab.tabId);
    if (t.running) await this.stopAndWait(t);
    if (this.cannotStart(t, tab)) return;
    const name = `Simulator: ${this.title(t)}`;
    let code: string;
    try {
      code = generate(t.file, name);
    } catch (e) {
      await message(String(e instanceof Error ? e.message : e), { title: "Simulator", kind: "error" });
      return;
    }
    t.started = serializeSimFile(t.file);
    t.hits = new Map();
    t.run = null;
    this.changed();
    const run = await scripts.runSource(name, code, { dir: t.path ? dirName(t.path) : null, path: t.path, tab });
    t.run = run;
    // Running unless it has already ended (a quick failure).
    t.running = run !== null && !scripts.runs.some((r) => r.run === run && !r.running);
    this.changed();
  }

  stop(tabId: string) {
    const t = this.tabs.get(tabId);
    if (t?.run !== null && t?.run !== undefined && t.running) scripts.stop(t.run);
  }

  private async stopAndWait(t: SimTab) {
    if (t.run === null) return;
    scripts.stop(t.run);
    for (let i = 0; i < 60 && t.running; i++) await new Promise((r) => setTimeout(r, 50));
  }

  // ---- files

  /** True when nothing unsaved would be lost, or the user agrees to lose it. */
  async confirmDiscard(t: SimTab, doing: string) {
    if (!this.dirty(t)) return true;
    return ask(`The simulator rules "${this.title(t)}" have unsaved changes. ${doing} anyway and lose them?`, {
      title: "Simulator",
      kind: "warning",
      okLabel: "Discard changes",
      cancelLabel: "Cancel",
    });
  }

  async newFile(tabId: string) {
    const t = this.get(tabId);
    if (!(await this.confirmDiscard(t, "Start new rules"))) return;
    t.file = newFile();
    t.path = null;
    t.saved = serializeSimFile(t.file);
    t.selected = null;
    this.forgetHits(t);
    this.changed();
  }

  async openFile(tabId: string, path?: string) {
    const t = this.get(tabId);
    if (!(await this.confirmDiscard(t, "Open another file"))) return;
    if (!path) {
      const picked = await open({ title: "Open simulator rules", multiple: false, filters: FILTER });
      if (typeof picked !== "string") return;
      path = picked;
    }
    try {
      const file = parseSimFile(await api.simFileRead(path));
      t.file = file;
      t.path = path;
      t.saved = serializeSimFile(file);
      t.selected = file.rules.length ? 0 : null;
      this.forgetHits(t);
      this.remember(path);
    } catch (e) {
      if (this.recent.includes(path) && /cannot read/i.test(String(e))) this.forget(path);
      await message(`${path}\n\n${e instanceof Error ? e.message : String(e)}`, { title: "Open simulator rules", kind: "error" });
    }
    this.changed();
  }

  async saveFile(tabId: string, as = false) {
    const t = this.get(tabId);
    let path = t.path;
    if (as || !path) {
      const picked = await save({ title: "Save simulator rules", defaultPath: path ?? "simulator.twsim", filters: FILTER });
      if (!picked) return false;
      path = /\.twsim$/i.test(picked) ? picked : `${picked}.twsim`;
    }
    const text = serializeSimFile(t.file);
    try {
      await api.simFileWrite(path, text);
    } catch (e) {
      await message(String(e), { title: "Save simulator rules", kind: "error" });
      return false;
    }
    t.path = path;
    t.saved = text;
    this.remember(path);
    this.changed();
    return true;
  }

  async exportScript(tabId: string) {
    const t = this.get(tabId);
    const stem = this.title(t).replace(/\.twsim$/i, "");
    let code: string;
    try {
      code = generate(t.file, `Simulator: ${this.title(t)}`);
    } catch (e) {
      await message(`Fix the rules first.\n\n${e instanceof Error ? e.message : String(e)}`, { title: "Export as script", kind: "error" });
      return;
    }
    const picked = await save({
      title: "Export the rules as a script",
      defaultPath: t.path ? `${t.path.replace(/\.twsim$/i, "")}.js` : `${stem}.js`,
      filters: [{ name: "JavaScript", extensions: ["js"] }],
    });
    if (!picked) return;
    const path = /\.js$/i.test(picked) ? picked : `${picked}.js`;
    try {
      await api.simFileWrite(path, code);
    } catch (e) {
      await message(String(e), { title: "Export as script", kind: "error" });
    }
  }

  /** Other rules now: the last run's counts would sit on the wrong rows. */
  private forgetHits(t: SimTab) {
    t.hits = new Map();
    if (!t.running) t.run = null;
  }

  private remember(path: string) {
    this.recent = [path, ...this.recent.filter((p) => p !== path)].slice(0, MAX_RECENT);
    localStorage.setItem(RECENT_KEY, JSON.stringify(this.recent));
  }

  forget(path: string) {
    this.recent = this.recent.filter((p) => p !== path);
    localStorage.setItem(RECENT_KEY, JSON.stringify(this.recent));
    this.changed();
  }

  // ---- tabs

  /** Before the user closes a tab: may its unsaved rules go? */
  async canCloseTab(tabId: string) {
    const t = this.tabs.get(tabId);
    return !t || this.confirmDiscard(t, "Close the tab");
  }

  /**
   * Before the whole window closes: ask about each tab whose rules have unsaved
   * changes (same question as for a tab). False as soon as the user cancels.
   * Nothing unsaved: true at once, no question.
   */
  async canCloseWindow() {
    for (const t of [...this.tabs.values()]) {
      if (this.dirty(t) && !(await this.confirmDiscard(t, "Close the window"))) return false;
    }
    return true;
  }

  /** The tab is gone: so is its simulator. */
  tabClosed(tabId: string) {
    const t = this.tabs.get(tabId);
    if (!t) return;
    if (t.running && t.run !== null) scripts.stop(t.run);
    this.tabs.delete(tabId);
    this.changed();
  }
}

export const simulators = new SimStore();
