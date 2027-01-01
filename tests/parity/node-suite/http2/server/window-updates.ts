import http2 from "node:http2";
import net from "node:net";

// A session and a stream give their window back in one update once half of it is
// due, whatever the size of the DATA frames. An update of zero, or one above
// the largest window, ends the session. Raw frames, because node's own client
// shows none of them.
const frame = (type: number, flags: number, stream: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
};
const field = (name: string, value: string) =>
  Buffer.concat([Buffer.from([0, name.length]), Buffer.from(name), Buffer.from([value.length]), Buffer.from(value)]);
const head = Buffer.concat([
  field(":method", "POST"),
  field(":scheme", "http"),
  field(":path", "/"),
  field(":authority", "x"),
]);
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const times = (count: number, bytes: Buffer) => Buffer.concat(Array(count).fill(bytes));
const increment = (by: number) => {
  const payload = Buffer.alloc(4);
  payload.writeUInt32BE(by);
  return payload;
};

// A reader that takes many frames at once gives more than half back.
const shown = (updates: string[], sends: Buffer[]) =>
  updates.sort().map((update) => (sends.length > 3 ? update.split(":")[0] : update)).join(" ");

interface Run {
  settings?: http2.Settings;
  reads?: boolean;
  sends: Buffer[];
}

async function run(name: string, { settings, reads = true, sends }: Run) {
  const told: string[] = [];
  let received = 0;
  const server = http2.createServer({ settings });
  server.on("stream", (stream) => {
    stream.on("error", (error: any) => told.push(`stream error ${error.code}`));
    stream.on("close", () => told.push("stream close"));
    if (reads) stream.on("data", (data: Buffer) => (received += data.length));
  });
  server.on("sessionError", (error: any) => told.push(`sessionError ${error.code} ${error.errno} ${error.message}`));
  const closed = new Promise<void>((done) => server.on("session", (session) => session.on("close", () => done())));
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  const updates: string[] = [];
  const goaway: string[] = [];
  const resets: number[] = [];
  let pong = 0;
  let input = Buffer.alloc(0);
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
      const end = 9 + input.readUIntBE(0, 3);
      if (input[3] === 3) resets.push(input.readUInt32BE(9));
      if (input[3] === 6) pong++;
      if (input[3] === 7) goaway.push(`${input.readUInt32BE(13)} ${input.toString("latin1", 17, end)}`);
      if (input[3] === 8) updates.push(`${input.readUInt32BE(5)}:${input.readUInt32BE(9)}`);
      input = input.subarray(end);
    }
  });
  socket.on("error", () => {});
  let open = true;
  socket.on("close", () => (open = false));
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0)]));
  socket.write(frame(1, 4, 1, head));
  await wait(50);
  let pings = 0;
  for (const bytes of sends) {
    socket.write(bytes);
    socket.write(frame(6, 0, 0, Buffer.alloc(8)));
    pings++;
    for (let i = 0; i < 400 && pong < pings && open; i++) await wait(5);
    await wait(50);
  }
  console.log(name, "open", open, "received", received, "updates", shown(updates, sends), "resets", resets.join());
  socket.destroy();
  await closed;
  for (const line of goaway) console.log("  goaway", line);
  for (const line of told) console.log(" ", line);
  await new Promise<void>((done) => server.close(() => done()));
}

const bytes = (count: number) => frame(0, 0, 1, Buffer.alloc(count));
const padded = frame(0, 8, 1, Buffer.concat([Buffer.from([100]), Buffer.alloc(200)]));

await run("below half a window", { sends: [times(100, bytes(300))] });
await run("half a window", { sends: [bytes(16384), bytes(16382), bytes(1)] });
await run("many small frames", { sends: Array(4).fill(times(120, bytes(100))) });
await run("unread", { reads: false, sends: [bytes(16384), bytes(16384)] });
await run("padding", { sends: Array(4).fill(times(50, padded)) });
await run("small window", { settings: { initialWindowSize: 1000 }, sends: [bytes(499), bytes(1), bytes(500)] });
await run("large window", { settings: { initialWindowSize: 100_000 }, sends: [times(3, bytes(16384)), bytes(848)] });
await run("zero for a stream", { sends: [frame(8, 0, 1, increment(0))] });
await run("zero for the session", { sends: [frame(8, 0, 0, increment(0))] });
await run("overflow of a stream", { sends: [frame(8, 0, 1, increment(0x7fffffff))] });
await run("overflow of the session", { sends: [frame(8, 0, 0, increment(0x7fffffff))] });
