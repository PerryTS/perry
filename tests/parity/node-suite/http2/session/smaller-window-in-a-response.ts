import http2 from "node:http2";
import net from "node:net";

// A client lowers its stream window in the middle of a response. What it has
// read by then must still come back to the server, which otherwise has a window
// below zero and can never send the rest. A raw server that keeps to the
// windows it was given.
const frame = (type: number, flags: number, stream: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
};
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const FIRST = 30_000;
const TOTAL = 32_000;

let sent = 0;
let allowed = FIRST;
let initial = 65_535;
let streamWindow = initial;
let sessionWindow = 65_535;
let asked = false;
let raw: net.Socket | undefined;

function send() {
  while (asked && sent < allowed) {
    const n = Math.min(allowed - sent, streamWindow, sessionWindow, 10_000);
    if (n <= 0) return;
    sent += n;
    streamWindow -= n;
    sessionWindow -= n;
    raw!.write(frame(0, sent === TOTAL ? 1 : 0, 1, Buffer.alloc(n)));
  }
}

const server = net.createServer((socket) => {
  raw = socket;
  let input = Buffer.alloc(0);
  let preface = 24;
  socket.on("error", () => {});
  socket.write(frame(4, 0, 0));
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    if (input.length < preface) return;
    input = input.subarray(preface);
    preface = 0;
    while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
      const end = 9 + input.readUIntBE(0, 3);
      if (input[3] === 1) {
        asked = true;
        socket.write(frame(1, 4, 1, Buffer.from([0x88])));
      }
      if (input[3] === 4 && input[4] === 0) {
        for (let at = 9; at < end; at += 6) {
          if (input.readUInt16BE(at) !== 4) continue;
          const value = input.readUInt32BE(at + 2);
          streamWindow += value - initial;
          initial = value;
        }
        socket.write(frame(4, 1, 0));
      }
      if (input[3] === 8) {
        if (input.readUInt32BE(5) === 0) sessionWindow += input.readUInt32BE(9);
        else streamWindow += input.readUInt32BE(9);
      }
      input = input.subarray(end);
    }
    send();
  });
});
await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
const session = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
session.on("error", (error: any) => console.log("session error", error.code));
const request = session.request({ ":path": "/" });
let received = 0;
let ended = false;
request.on("data", (data: Buffer) => (received += data.length));
request.on("end", () => (ended = true));
request.on("error", (error: any) => console.log("request error", error.code));
for (let i = 0; i < 400 && received < FIRST; i++) await wait(5);
console.log("before the new setting", received);
await new Promise<void>((done) => session.settings({ initialWindowSize: 1000 }, () => done()));
allowed = TOTAL;
send();
for (let i = 0; i < 400 && !ended; i++) await wait(5);
console.log("after it", received, "ended", ended);
session.destroy();
raw!.destroy();
server.close();
