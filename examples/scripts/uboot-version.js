/// <reference path="termworker.d.ts" />
// Checks the boot loader of the connected board: asks the U-Boot prompt "=> " for its version and
// reports PASS or FAIL in the Script output panel. Run it while the board is at the U-Boot prompt:
// stop autoboot first (press a key during "Hit any key to stop autoboot"), or run the demo server
// with: node testserver.mjs 5555 --uboot
// waitFor() only sees output that arrives after the script starts, so a prompt already on the
// screen is not waited for: command() sends the line and waits for the next prompt.
const out = await tab.command("version", { prompt: /=> $/, timeout: 5000 });
const m = stripAnsi(out).match(/U-Boot (\d{4}\.\d{2})/);
await ui.result(m ? "PASS" : "FAIL", m ? `boot loader ${m[0]}` : "version line not found");
