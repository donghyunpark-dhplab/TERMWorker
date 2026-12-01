/// <reference path="termworker.d.ts" />
// A simulated device on the tab you run this from: connect the PC's serial port
// to the host that expects the device, run the script, and the script answers.
// The Simulator panel (status bar) builds the same kind of script from a table;
// "Export as script…" there is a good start for your own.
//
// Rules are tried from the top. Only the first rule whose pattern matches the end
// of the received bytes runs, and the bytes it matched are used up: put longer
// patterns first.

const sim = tab.simulator({ log: true }); // log: RX/TX lines in the output panel

// Text commands, answered with text (m.send sends exactly these bytes, UTF-8).
sim.on("AT\r", (m) => m.send("OK\r\n"));
sim.on("ATI\r", (m) => m.send("TermWorker simulated modem\r\nOK\r\n"));

// A request AA 55 <id> 01 (?? is any byte): five records 01 <n> <id>, 50 ms apart.
// A request that comes while the rule still runs waits its turn ("queue");
// the default, "ignore", drops it.
sim.on(
  sim.hex("AA 55 ?? 01"),
  async (m) => {
    for (let n = 0; n < 5; n++) {
      m.send([0x01, n, m.bytes[2]]);
      await sim.sleep(50); // ends the rule if the simulator stops
    }
  },
  { ifRunning: "queue" },
);

// ENQ → ACK. A number is one byte; any send works, tab.sendBytes too.
sim.on(0x05, () => tab.sendBytes([0x06]));

// What the table cannot do: compute. STX a b ETX → ACK (a XOR b).
sim.on(sim.hex("02 ?? ?? 03"), (m) => m.send([0x06, m.bytes[1] ^ m.bytes[2]]));

// "BYE" ends the simulator; the script then goes on after sim.run().
sim.on("BYE\r", () => sim.stop());

await sim.run(); // until sim.stop() or the Stop button
for (const s of sim.stats()) print(`rule #${s.rule}: ${s.hits} hit${s.hits === 1 ? "" : "s"}`);
