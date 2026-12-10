/// <reference path="termworker.d.ts" />
// Simulator: mixed.twsim
// Made by TermWorker from a simulator rule table. Rules are tried from the top;
// only the first rule that matches the end of the received bytes runs, and the
// bytes it matched are used up. Repeats yield once per turn so that other rules
// and Stop keep working.

if (!tab) throw new Error("Run this from the tab of the port to simulate a device on");
const sim = tab.simulator({ log: true });

// #1  On start
sim.onStart(async (m) => {
  m.send("boot é \x1B[0m\r\n{x}");
  await sim.sleep(1500);
  m.log("up " + "\x80" + " {");
});

// #2  (disabled) When received "dis abled" (Text): Send "x"

// #3  When received AA 55 ?? 01 (Hex bytes); if still running: queue
sim.on(sim.hex("AA 55 ?? 01"), async (m) => {
  let rx = m.bytes;
  m.send(sim.cat(0x01, sim.at(rx, 2), sim.at(rx, -1), rx.slice(1, 3), rx.slice(0, 2), rx.slice(-2), rx));
  m.log("got " + hex([sim.at(rx, 0)]) + " " + hex(rx.slice(1)) + " " + hex(rx));
  rx = await sim.waitFor("OK\r", { timeout: 2500 });
  m.send(sim.cat(sim.at(rx, 2)));
  // Repeat 3 times
  for (let i = 0; i < 3; i++) {
    m.send(sim.cat("n=", String(i), "\r"));
    // Repeat 2 times
    for (let j = 0; j < 2; j++) {
      m.send(sim.cat(i + 1, j - 1, 0x0D, 0x0A));
      m.log(String(i) + String(j + 10));
      await sim.yield();
    }
    await sim.yield();
  }
  // Repeat until ETX is received (at most 50 times)
  const until1 = sim.latch(0x03 /* ETX */);
  for (let i = 0; !until1.hit && i < 50; i++) {
    await sim.sleep(10);
    await sim.yield();
  }
  until1.cancel();
  // Repeat until 1B is received (at most 1 time)
  const until2 = sim.latch(0x1B);
  for (let i = 0; !until2.hit && i < 1; i++) {
    await sim.yield();
  }
  until2.cancel();
  // Repeat until the simulator is stopped
  for (let i = 0; sim.running; i++) {
    sim.stop();
    return;
    await sim.yield();
  }
  rx = await sim.waitFor(sim.hex("FF ??"));
}, { ifRunning: "queue", rule: 3 });

// #4  When received 'ñ' (Char)
sim.on("ñ", async (m) => {
  // nothing to do: the match is only counted
});

// #5  When received '' (Char)
sim.on(0x1B /* ESC */, async (m) => {
  m.send("tab\there \u2028 \x7F \x85");
});

// #6  When received 7 (Hex byte)
sim.on(0x07, async (m) => {
  m.log("ÿ" + "Ã");
});

// #7  When received "a\x01b\x90" (Text); if still running: queue
sim.on([0x61, 0x01, 0x62, 0x90], async (m) => {
  m.send([0xFF]);
}, { ifRunning: "queue" });

await sim.run();
