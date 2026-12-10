/// <reference path="termworker.d.ts" />
// Simulator: busy.twsim
// Made by TermWorker from a simulator rule table. Rules are tried from the top;
// only the first rule that matches the end of the received bytes runs, and the
// bytes it matched are used up. Repeats yield once per turn so that other rules
// and Stop keep working.

if (!tab) throw new Error("Run this from the tab of the port to simulate a device on");
const sim = tab.simulator({ log: false });

// #1  On start
sim.onStart(async (m) => {
  // Repeat until the simulator is stopped
  for (let i = 0; sim.running; i++) {
    await sim.yield();
  }
});

// #2  On start
sim.onStart(async (m) => {
  m.send("hello\r\n");
});

// #3  When received "P" (Text)
sim.on("P", async (m) => {
  m.send("pong");
});

// #4  When received "S" (Text)
sim.on("S", async (m) => {
  m.log("stopping");
  sim.stop();
  return;
  m.send("after stop");
});

await sim.run();
