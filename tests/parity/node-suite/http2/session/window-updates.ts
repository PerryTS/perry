import http2 from "node:http2";
import net from "node:net";

// A client gives its window back in one update once half of it is due, and a
// wrong update of its server ends the session. A raw server, because node's own
// shows no update.
const frame = (type: number, flags: number, stream: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
};
const increment = (by: number) => {
  const payload = Buffer.alloc(4);
  payload.writeUInt32BE(by);
  return payload;
};
const times = (count: number, bytes: Buffer) => Buffer.concat(Array(count).fill(bytes));
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const bytes = (count: number) => frame(0, 0, 1, Buffer.alloc(count));

// A reader that takes many frames at once gives more than half back.
const shown = (updates: string[], sends: Buffer[]) =>
  updates.sort().map((update) => (sends.length > 3 ? update.split(":")[0] : update)).join(" ");

async function run(name: string, sends: Buffer[], ...settings: http2.Settings[]) {
  const updates: string[] = [];
  const goaway: string[] = [];
  let pong = 0;
  let asked = false;
  let raw: net.Socket | undefined;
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
        if (input[3] === 1) asked = true;
        if (input[3] === 4 && input[4] === 0) socket.write(frame(4, 1, 0));
        if (input[3] === 6) pong++;
        if (input[3] === 7) goaway.push(`${input.readUInt32BE(13)}`);
        if (input[3] === 8) updates.push(`${input.readUInt32BE(5)}:${input.readUInt32BE(9)}`);
        input = input.subarray(end);
      }
    });
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const session = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
  const told: string[] = [];
  let open = true;
  session.on("error", (error: any) => told.push(`session error ${error.code} ${error.errno} ${error.message}`));
  const closed = new Promise<void>((done) => session.on("close", () => done()));
  closed.then(() => (open = false));
  const request = session.request({ ":path": "/" });
  let received = 0;
  request.on("data", (data: Buffer) => (received += data.length));
  request.on("error", (error: any) => told.push(`request error ${error.code}`));
  for (const some of settings) await new Promise<void>((done) => session.settings(some, () => done()));
  while (!asked) await wait(5);
  raw!.write(frame(1, 4, 1, Buffer.from([0x88])));
  for (let i = 0; i < sends.length && open; i++) {
    raw!.write(Buffer.concat([sends[i], frame(6, 0, 0, Buffer.alloc(8))]));
    for (let tries = 0; tries < 400 && pong <= i && open; tries++) await wait(5);
    await wait(50);
  }
  console.log(name, "open", open, "received", received, "updates", shown(updates, sends));
  session.destroy();
  await closed;
  if (!told.length) goaway.length = 0;
  for (const line of goaway) console.log("  goaway", line);
  for (const line of told) console.log(" ", line);
  raw!.destroy();
  await new Promise<void>((done) => server.close(() => done()));
}

await run("below half a window", [times(100, bytes(300))]);
await run("many small frames", Array(4).fill(times(120, bytes(100))));
await run("smaller window", [bytes(499), bytes(1), bytes(500)], { initialWindowSize: 1000 });
await run("larger window", [times(3, bytes(16384)), bytes(848)], { initialWindowSize: 100_000 });
await run("another setting after it", [bytes(400), bytes(100)], { initialWindowSize: 1000 }, { maxHeaderListSize: 20_000 });
await run("zero for a stream", [frame(8, 0, 1, increment(0))]);
await run("overflow of a stream", [frame(8, 0, 1, increment(0x7fffffff))]);
