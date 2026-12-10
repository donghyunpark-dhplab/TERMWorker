// Local raw-TCP demo peers for screenshots and manual checks of the Simulator and HDLC panels.
//
//   node scripts/dev/demopeer.mjs at   [port]   default port 5556
//   node scripts/dev/demopeer.mjs hdlc [port]   default port 5557
//
// Both wait for the first byte from the client (press Enter in the tab once the Simulator is
// running, or once HDLC is switched on) and then start, so nothing is lost before you are ready.
//
// at:   sends AT commands one after another and echoes back whatever the client answers, so a
//       Simulator on the tab shows the exchange in the console and the hit counts go up.
// hdlc: sends HDLC frames (7E flag, FCS-16, little endian, no address/control); one has a wrong FCS.
import net from "node:net";

const mode = process.argv[2] ?? "at";
const port = Number(process.argv[3] ?? (mode === "hdlc" ? 5557 : 5556));

// CRC-16/X-25 (RFC 1662), the FCS-16 of the HDLC panel.
function fcs16(data) {
  let crc = 0xffff;
  for (const b of data) {
    crc ^= b;
    for (let i = 0; i < 8; i++) crc = crc & 1 ? (crc >> 1) ^ 0x8408 : crc >> 1;
  }
  return ~crc & 0xffff;
}

// One frame on the wire; `damage` flips a bit of the FCS. Only 7E and 7D are escaped.
function frame(payload, damage = false) {
  const body = Buffer.from(payload);
  const fcs = fcs16(body) ^ (damage ? 0x0100 : 0);
  const all = Buffer.concat([body, Buffer.from([fcs & 0xff, fcs >> 8])]);
  const out = [0x7e];
  for (const b of all) {
    if (b === 0x7e || b === 0x7d) out.push(0x7d, b ^ 0x20);
    else out.push(b);
  }
  out.push(0x7e);
  return Buffer.from(out);
}

const AT_SEQUENCE = ["AT", "ATI", "AT+CSQ", "AT+CGMR", "AT", "AT+CSQ"];

const HDLC_FRAMES = [
  { data: "STATUS link=up rssi=-61" },
  { data: [0x01, 0x10, 0x00, 0x2a, 0xc3, 0x00, 0x04] },
  { data: "CFG ack seq=17" },
  { data: [0x57, 0x80, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88], damage: true },
  { data: "PING 0004" },
  { data: "STATUS temp=48C fan=on" },
];

net
  .createServer((sock) => {
    sock.on("error", () => {});
    let started = false;
    const start = () => {
      if (started) return;
      started = true;
      if (mode === "hdlc") {
        HDLC_FRAMES.forEach((f, i) => setTimeout(() => sock.write(frame(f.data, f.damage)), 300 + i * 250));
      } else {
        AT_SEQUENCE.forEach((c, i) => setTimeout(() => sock.write(`${c}\r`), 400 + i * 600));
      }
    };
    if (mode === "hdlc") {
      sock.write(
        [
          "\x1b[1;36mGateway modem\x1b[0m console",
          "[    0.412] modem: reset \x1b[32mok\x1b[0m",
          "[    0.418] modem: frame link ready",
          "root@gateway:~# ",
        ].join("\r\n"),
      );
    } else {
      sock.write("AT host ready, waiting for the device...\r\n");
    }
    sock.on("data", (d) => {
      if (mode === "at") sock.write(d); // show the device's answers in the console
      start();
    });
  })
  .listen(port, "127.0.0.1", () => console.log(`${mode} peer listening ${port}`));
