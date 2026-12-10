/// <reference path="termworker.d.ts" />
// Simulator: flow.twsim
// Made by TermWorker from a simulator rule table. Rules are tried from the top;
// only the first rule that matches the end of the received bytes runs, and the
// bytes it matched are used up. Repeats yield once per turn so that other rules
// and Stop keep working.

if (!tab) throw new Error("Run this from the tab of the port to simulate a device on");
const sim = tab.simulator({ log: false });

// #1  When received "GO" (Text)
sim.on("GO", async (m) => {
  // Repeat until "X" is received (at most 1000 times)
  const until1 = sim.latch("X");
  for (let i = 0; !until1.hit && i < 1000; i++) {
    m.send(".");
    await sim.sleep(20);
    await sim.yield();
  }
  until1.cancel();
  m.send("!");
});

// #2  When received "MAX" (Text)
sim.on("MAX", async (m) => {
  // Repeat until "never" is received (at most 3 times)
  const until1 = sim.latch("never");
  for (let i = 0; !until1.hit && i < 3; i++) {
    m.send("m");
    await sim.yield();
  }
  until1.cancel();
  m.send("|");
});

// #3  When received "W" (Text)
sim.on("W", async (m) => {
  let rx = m.bytes;
  m.send("w?");
  rx = await sim.waitFor("ok", { timeout: 300 });
  m.send(sim.cat("got ", rx));
});

// #4  When received "I" (Text)
sim.on("I", async (m) => {
  m.send("i<");
  await sim.sleep(200);
  m.send(">");
});

// #5  When received "Q" (Text); if still running: queue
sim.on("Q", async (m) => {
  m.send("q<");
  await sim.sleep(200);
  m.send(">");
}, { ifRunning: "queue" });

// #6  When received "N" (Text)
sim.on("N", async (m) => {
  let rx = m.bytes;
  // Repeat 2 times
  for (let i = 0; i < 2; i++) {
    rx = await sim.waitFor(sim.hex("?? 0D"), { timeout: 2000 });
    m.send(sim.cat(sim.at(rx, 0)));
    await sim.yield();
  }
});

await sim.run();
