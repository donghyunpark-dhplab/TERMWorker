/// <reference path="termworker.d.ts" />
// Simulator: basic.twsim
// Made by TermWorker from a simulator rule table. Rules are tried from the top;
// only the first rule that matches the end of the received bytes runs, and the
// bytes it matched are used up. Repeats yield once per turn so that other rules
// and Stop keep working.

if (!tab) throw new Error("Run this from the tab of the port to simulate a device on");
const sim = tab.simulator({ log: true });

// #1  When received AA 55 ?? 01 (Hex bytes)
sim.on(sim.hex("AA 55 ?? 01"), async (m) => {
  const rx = m.bytes;
  m.send(sim.cat(0x01, sim.at(rx, 2), sim.at(rx, -1), rx.slice(1, 3)));
});

// #2  When received 55 01 (Hex bytes)
sim.on(sim.hex("55 01"), async (m) => {
  m.send("A");
});

// #3  When received 01 (Hex byte)
sim.on(0x01, async (m) => {
  m.send("B");
});

// #4  When received "AT\r" (Text)
sim.on("AT\r", async (m) => {
  m.send("OK\r\n");
});

// #5  When received "RPT" (Text)
sim.on("RPT", async (m) => {
  // Repeat 3 times
  for (let i = 0; i < 3; i++) {
    m.send(sim.cat(i, i + 1, i - 1));
    await sim.yield();
  }
});

// #6  When received "TXT" (Text)
sim.on("TXT", async (m) => {
  const rx = m.bytes;
  // Repeat 2 times
  for (let i = 0; i < 2; i++) {
    // Repeat 2 times
    for (let j = 0; j < 2; j++) {
      m.send(sim.cat(String(i), String(j), ","));
      await sim.yield();
    }
    await sim.yield();
  }
  m.send(sim.cat(rx.slice(0, 2), "{}\x7F", 0xFF, "\r"));
});

// #7  When received ENQ (Char)
sim.on(0x05 /* ENQ */, async (m) => {
  m.send([0x06]);
});

// #8  When received CC CC (Hex bytes)
sim.on(sim.hex("CC CC"), async (m) => {
  m.send("c");
});

// #9  (disabled) When received "OFF" (Text): Send "never"

// #10  When received "LOG" (Text)
sim.on("LOG", async (m) => {
  const rx = m.bytes;
  m.log("got " + hex(rx) + " last=" + hex([sim.at(rx, -1)]));
  m.send("logged");
}, { rule: 10 });

await sim.run();
