// Local raw-TCP test server for manual UI checks: colored output, Korean text, echo.
// It also answers the command "version" (a U-Boot-like version line), so a script has something to check.
//
// Usage: node testserver.mjs [port] [--uboot]
//   (default)  prints the banner and ends at the OpenWrt shell prompt "root@OpenWrt:~# ".
//   --uboot    the console stops autoboot at the U-Boot prompt "=> " instead. It understands
//              version, help and printenv; anything else answers "Unknown command 'x' - try 'help'".
//              Without the flag, sending any key during "Hit any key to stop autoboot" also stops it there.
import net from "node:net";

const args = process.argv.slice(2);
const uboot = args.includes("--uboot");
const port = Number(args.find((a) => !a.startsWith("--")) ?? 5555);

const VERSION = [
  "\x1b[1;36mU-Boot 2024.01\x1b[0m (Nov 20 2026 - 09:12:44 +0900)",
  "",
  "aarch64-linux-gnu-gcc (GCC) 12.3.0",
  "GNU ld (GNU Binutils) 2.40",
];
const HELP = ["?       - alias for 'help'", "boot    - boot default, i.e., run 'bootcmd'", "help    - print command description/usage", "printenv- print environment variables", "reset   - Perform RESET of the CPU", "version - print monitor, compiler and linker version"];
const ENV = ["baudrate=115200", "bootdelay=3", "ipaddr=192.168.1.1", "serverip=192.168.1.10", "ethaddr=00:11:22:33:44:55"];

function uReply(cmd) {
  if (cmd === "") return [];
  if (cmd === "version") return VERSION;
  if (cmd === "help" || cmd === "?") return HELP;
  if (cmd === "printenv") return ENV;
  return [`Unknown command '${cmd}' - try 'help'`];
}

net
  .createServer((sock) => {
    const head = [
      "\x1b[1;36mU-Boot 2024.01\x1b[0m (Nov 20 2026 - 09:12:44 +0900)",
      "",
      "CPU:   \x1b[33mMediaTek MT7981\x1b[0m   DRAM:  \x1b[32m512 MiB\x1b[0m",
      "Net:   eth0: \x1b[32mlink up\x1b[0m 1000Mbps full duplex",
      "한글 출력 테스트: 안녕하세요, TermWorker 입니다. ✓",
      "\x1b[41;97m ERROR \x1b[0m sample error line   \x1b[43;30m WARN \x1b[0m sample warning",
      "┌──────────────┬──────────┐",
      "│ box drawing  │ 256 col  │",
      "└──────────────┴──────────┘",
      "",
      "Hit any key to stop autoboot:  0",
    ];
    // In the default mode, a key sent right after the banner still stops the autoboot.
    let stopped = uboot;
    let prompt = uboot ? "=> " : "root@OpenWrt:~# ";
    sock.write(head.join("\r\n") + "\r\n" + prompt);
    const born = Date.now();
    let line = "";
    sock.on("data", (d) => {
      const text = d.toString("utf8");
      if (!stopped && Date.now() - born < 1500) {
        stopped = true;
        prompt = "=> ";
        sock.write("\r\n" + prompt);
        return;
      }
      let out = "";
      for (const ch of text) {
        if (ch === "\r" || ch === "\n") {
          if (ch === "\n" && line === "") continue;
          const cmd = line.trim();
          out += "\r\n";
          if (stopped) {
            out += uReply(cmd).map((l) => l + "\r\n").join("") + prompt;
          } else {
            if (cmd === "version") out += VERSION[0] + "\r\n";
            out += prompt;
          }
          line = "";
        } else {
          line += ch;
          out += ch;
        }
      }
      sock.write(out);
    });
    sock.on("error", () => {});
  })
  .listen(port, "127.0.0.1", () => console.log(`listening ${port}${uboot ? " (u-boot mode)" : ""}`));
