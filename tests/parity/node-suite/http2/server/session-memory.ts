import http2 from "node:http2";
import net from "node:net";

// A connection that fills `maxSessionMemory` with open streams gets the next
// ones refused with ENHANCE_YOUR_CALM, and loses the connection after `maxSessionRejectedStreams` of them.
const frame = (type: number, flags: number, stream: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
};
const field = (name: string, value: string) => {
  const length = Buffer.from([0x7f, (value.length - 127) & 127 | 128, (value.length - 127) >> 7]);
  const size = value.length < 127 ? Buffer.from([value.length]) : length;
  return Buffer.concat([Buffer.from([0, name.length]), Buffer.from(name), size, Buffer.from(value)]);
};
const head = Buffer.concat([
  field(":method", "GET"),
  field(":scheme", "http"),
  field(":path", "/"),
  field(":authority", "x"),
  field("x-long", "v".repeat(8000)),
]);

async function run(name: string, options: http2.ServerOptions, streams: number) {
  let handled = 0;
  const server = http2.createServer(options, () => {
    handled++;
  });
  server.on("sessionError", () => {});
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const socket = net.connect((server.address() as any).port, "127.0.0.1");
  const resets = new Set<number>();
  let goaway = -1;
  let calm = 0;
  let input = Buffer.alloc(0);
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
      const end = 9 + input.readUIntBE(0, 3);
      if (input[3] === 3) resets.add(input.readUInt32BE(9));
      if (input[3] === 3 && input.readUInt32BE(9) === 11) calm++;
      if (input[3] === 7) goaway = input.readUInt32BE(13);
      input = input.subarray(end);
    }
  });
  let open = true;
  socket.on("error", () => {});
  socket.on("close", () => (open = false));
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0)]));
  for (let sent = 0; sent < streams && open; ) {
    const frames: Buffer[] = [];
    for (let i = 0; i < 50 && sent < streams; i++, sent++) frames.push(frame(1, 5, 2 * sent + 1, head));
    socket.write(Buffer.concat(frames));
    await new Promise((done) => setTimeout(done, 5));
  }
  await new Promise((done) => setTimeout(done, 100));
  console.log(name, "calm", calm > 0, "goaway", goaway, "open", open, "bounded", handled < streams);
  socket.destroy();
  await new Promise<void>((closed) => server.close(() => closed()));
}

await run("below", {}, 800);
await run("above", { maxSessionRejectedStreams: 5000 }, 1400);
await run("own memory", { maxSessionMemory: 1, maxSessionRejectedStreams: 5000 }, 400);
await run("own refusals", { maxSessionMemory: 1, maxSessionRejectedStreams: 3 }, 400);
