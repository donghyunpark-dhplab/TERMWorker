// Checks the simulator rule checker and code generator (src/lib/simulator.ts),
// and keeps the generated fixtures that `cargo test` runs up to date.
//
//   node scripts/dev/simgen-test.mts           check (fails if a fixture is stale)
//   node scripts/dev/simgen-test.mts --write   rewrite the fixtures
//
// Node 22.18+ runs TypeScript directly (type stripping); no packages needed.

import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import {
  check,
  generate,
  newAction,
  newFile,
  newRule,
  parseSimFile,
  serializeSimFile,
  summary,
  type Action,
  type Rule,
  type SimFile,
} from "../../src/lib/simulator.ts";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const fixtures = join(root, "src-tauri", "src", "script", "sim_fixtures");
const write = process.argv.includes("--write");

let failed = 0;
let passed = 0;
function test(name: string, fn: () => void) {
  try {
    fn();
    passed++;
  } catch (e) {
    failed++;
    console.error(`FAIL ${name}\n  ${e instanceof Error ? e.message : String(e)}`);
  }
}
function eq(a: unknown, b: unknown, what = "") {
  const x = JSON.stringify(a);
  const y = JSON.stringify(b);
  if (x !== y) throw new Error(`${what}\n  got      ${x}\n  expected ${y}`);
}

const rule = (trigger: Rule["trigger"], actions: Action[], extra: Partial<Rule> = {}): Rule => ({
  ...newRule(),
  trigger,
  actions,
  ...extra,
});
const file = (...rules: Rule[]): SimFile => ({ ...newFile(), rules });
/** Problems as "rule/path/field: message" (path "-" for the trigger). */
const problems = (f: SimFile) => check(f).map((p) => `${p.rule}/${p.path ? p.path.join(".") : "-"}/${p.field}: ${p.message}`);
const text = (value: string) => ({ kind: "text" as const, value });
const hexp = (value: string) => ({ kind: "hex" as const, value });

// ---------------------------------------------------------------- checking

test("a good rule has no problems", () => {
  eq(problems(file(rule(text("AT\\r"), [{ type: "sendText", text: "OK\\r\\n" }]))), []);
});

test("empty and bad patterns", () => {
  const p = problems(
    file(
      rule(text(""), []),
      rule(hexp("AA 5"), []),
      rule(hexp("AA GG"), []),
      rule({ kind: "byte", value: "123" }, []),
      rule({ kind: "char", value: "AB" }, []),
      rule({ kind: "char", value: "ack" }, []),
      rule(text("A\\q"), []),
      rule(text("\\x4"), []),
      rule({ kind: "start", value: "" }, []),
    ),
  );
  eq(p.length, 7, p.join("\n"));
  for (const [i, start] of [
    [0, "0/-/trigger: Enter the text"],
    [1, '1/-/trigger: "5" is not hex'],
    [2, '2/-/trigger: "GG" is not hex'],
    [3, "3/-/trigger: One byte"],
    [4, "4/-/trigger: One character"],
    [5, "6/-/trigger: Unknown escape \\q"],
    [6, "7/-/trigger: \\x needs two hex digits"],
  ] as const) {
    if (!p[i].startsWith(start)) throw new Error(`${p[i]} does not start with ${start}`);
  }
});

test("send hex and placeholders", () => {
  const p = problems(
    file(
      rule(hexp("AA ?? 01"), [
        { type: "sendHex", hex: "01 {rx[2]} {rx[-3]} {rx[1:]} {rx}" },
        { type: "sendHex", hex: "{rx[3]}" },
        { type: "sendHex", hex: "{rx[-4]}" },
        { type: "sendHex", hex: "01 ??" },
        { type: "sendHex", hex: "" },
        { type: "sendHex", hex: "{x}" },
        { type: "sendText", text: "{rx" },
        { type: "sendText", text: "{{rx}" },
        { type: "sendText", text: "" },
      ]),
    ),
  );
  eq(
    p.map((x) => x.split(":")[0]),
    ["0/1/hex", "0/2/hex", "0/3/hex", "0/4/hex", "0/5/hex", "0/6/text", "0/8/text"],
    p.join("\n"),
  );
  if (!p[0].includes("{rx[3]} is out of range: rx has 3 bytes")) throw new Error(p[0]);
});

test("{i} only inside repeats; nesting", () => {
  const p = problems(
    file(
      rule(text("X"), [
        { type: "sendText", text: "{i}" },
        { type: "repeat", count: 2, actions: [{ type: "sendHex", hex: "{i} {j}" }] },
        {
          type: "repeat",
          count: 2,
          actions: [{ type: "repeat", count: 2, actions: [{ type: "sendHex", hex: "{i-1} {j+2}" }] }],
        },
        {
          type: "repeat",
          count: 1,
          actions: [
            { type: "repeat", count: 1, actions: [{ type: "repeat", count: 1, actions: [{ type: "repeat", count: 1, actions: [] }] }] },
          ],
        },
      ]),
    ),
  );
  eq(p.map((x) => x.split(":")[0]), ["0/0/text", "0/1.0/hex", "0/3.0.0.0/type"], p.join("\n"));
});

test("number ranges", () => {
  const p = problems(
    file(
      rule(text("X"), [
        { type: "sleep", ms: -1 },
        { type: "sleep", ms: 86_400_001 },
        { type: "sleep", ms: 1.5 },
        { type: "sleep", ms: null },
        { type: "sleep", ms: 0 },
        { type: "repeat", count: 0, actions: [] },
        { type: "repeat", count: 1_000_001, actions: [] },
        { type: "repeatUntil", until: "stopped", pattern: text(""), max: null, actions: [] },
        { type: "repeatUntil", until: "stopped", pattern: text(""), max: 0, actions: [] },
        { type: "repeatUntil", until: "received", pattern: text(""), max: 5, actions: [] },
        { type: "waitFor", pattern: text("ok"), timeoutMs: 0 },
        { type: "waitFor", pattern: hexp(""), timeoutMs: -5 },
      ]),
    ),
  );
  eq(
    p.map((x) => x.split(":")[0]),
    ["0/0/ms", "0/1/ms", "0/2/ms", "0/3/ms", "0/5/count", "0/6/count", "0/8/max", "0/9/pattern", "0/11/pattern", "0/11/timeoutMs"],
    p.join("\n"),
  );
});

test("{rx} follows Wait for, also in loops; On start has none", () => {
  const p = problems(
    file(
      rule({ kind: "start", value: "" }, [
        { type: "sendHex", hex: "{rx}" },
        { type: "waitFor", pattern: text("ab"), timeoutMs: 0 },
        { type: "sendHex", hex: "{rx[1]} {rx[-2]}" },
        { type: "sendHex", hex: "{rx[2]}" },
      ]),
      rule(text("abc"), [
        // the first turn has 3 bytes, the next ones 1: the length is unknown
        { type: "repeat", count: 2, actions: [{ type: "sendHex", hex: "{rx[2]}" }, { type: "waitFor", pattern: text("z"), timeoutMs: 0 }] },
        { type: "sendHex", hex: "{rx[0]}" },
        { type: "sendHex", hex: "{rx[1]}" },
      ]),
    ),
  );
  eq(p.map((x) => x.split(":")[0]), ["0/0/hex", "0/3/hex", "1/2/hex"], p.join("\n"));
});

test("a bad trigger is the only problem: {rx} is not blamed for it", () => {
  const p = problems(file(rule(hexp("AA 5G"), [{ type: "sendHex", hex: "{rx[0]} {rx[7]}" }])));
  eq(p.map((x) => x.split(":")[0]), ["0/-/trigger"], p.join("\n"));
});

test("only enabled rules block; generate refuses problems", () => {
  const f = file(rule(text(""), [], { enabled: false }), rule(text("A"), []));
  generate(f, "x"); // fine: the bad rule is off
  f.rules[0].enabled = true;
  let threw = false;
  try {
    generate(f, "x");
  } catch {
    threw = true;
  }
  eq(threw, true, "generate should throw");
});

test("file round trip", () => {
  const f = file(
    rule(text("A"), [
      newAction("sendText"),
      newAction("sendHex"),
      newAction("sleep"),
      { ...newAction("repeat"), actions: [newAction("log")] } as Action,
      newAction("repeatUntil"),
      newAction("waitFor"),
      newAction("stop"),
    ]),
  );
  const t = serializeSimFile(f);
  eq(parseSimFile(t), f);
  eq(serializeSimFile(parseSimFile(t)), t);
  for (const bad of ["{", "[]", '{"version":2,"rules":[]}', '{"version":1,"rules":[{"actions":[{"type":"jump"}]}]}']) {
    let threw = false;
    try {
      parseSimFile(bad);
    } catch {
      threw = true;
    }
    eq(threw, true, bad);
  }
});

test("summary", () => {
  eq(
    summary([
      { type: "sendText", text: "OK\\r\\n" },
      { type: "repeat", count: 3, actions: [{ type: "sendHex", hex: "01 {i}" }, { type: "sleep", ms: 10 }] },
      { type: "waitFor", pattern: hexp("aa"), timeoutMs: 500 },
    ]),
    'Send "OK\\r\\n" · Repeat 3× [Send 01 {i} · Sleep 10 ms] · Wait for AA (500 ms)',
  );
});

// ---------------------------------------------------------------- generated code

test("generated code: literals and escapes", () => {
  const code = generate(
    file(
      rule(text('say "\\\\hi"\\t'), [{ type: "sendText", text: "{rx[0]}\\x80\\n" }]),
      rule({ kind: "char", value: "ACK" }, [{ type: "sendHex", hex: "15" }]),
      rule({ kind: "char", value: "é" }, [{ type: "log", text: "n={rx[-1]} all={rx}" }]),
      rule(text("\\\\u0041\\\\x00\\x7F\\0"), [{ type: "sendText", text: "\\\\u00ff" }]),
    ),
    "Simulator: test\nnext line",
  );
  const want = [
    "// Simulator: test next line",
    'sim.on("say \\"\\\\hi\\"\\t", async (m) => {',
    "  m.send(sim.cat(sim.at(rx, 0), 0x80, \"\\n\"));",
    "sim.on(0x06 /* ACK */, async (m) => {",
    "  m.send([0x15]);",
    'sim.on("é", async (m) => {',
    '  m.log("n=" + hex([sim.at(rx, -1)]) + " all=" + hex(rx));',
    // a typed backslash stays a backslash; control characters show as \xNN
    'sim.on("\\\\u0041\\\\x00\\x7F\\x00", async (m) => {',
    '  m.send("\\\\u00ff");',
  ];
  for (const line of want) if (!code.split("\n").includes(line)) throw new Error(`missing line ${line}\n${code}`);
});

// Every fixture: generate, compare with the committed .js, and syntax-check it.
const tmp = mkdtempSync(join(tmpdir(), "simgen-"));
try {
  for (const name of readdirSync(fixtures).filter((n) => n.endsWith(".twsim")).sort()) {
    test(`fixture ${name}`, () => {
      const f = parseSimFile(readFileSync(join(fixtures, name), "utf8"));
      const code = generate(f, `Simulator: ${name}`);
      const out = join(fixtures, name.replace(/\.twsim$/, ".js"));
      if (write) writeFileSync(out, code);
      else {
        let old = "";
        try {
          old = readFileSync(out, "utf8");
        } catch {
          // missing
        }
        if (old.replace(/\r\n/g, "\n") !== code.replace(/\r\n/g, "\n")) throw new Error(`${out} is stale: run node scripts/dev/simgen-test.mts --write`);
      }
      const mjs = join(tmp, name.replace(/\.twsim$/, ".mjs"));
      writeFileSync(mjs, code);
      execFileSync(process.execPath, ["--check", mjs], { stdio: "pipe" });
    });
  }
} finally {
  rmSync(tmp, { recursive: true, force: true });
}

console.log(`${passed} passed, ${failed} failed${write ? " (fixtures written)" : ""}`);
process.exit(failed ? 1 : 0);
