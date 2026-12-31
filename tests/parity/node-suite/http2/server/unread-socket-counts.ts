import http2 from "node:http2";
import net from "node:net";

// Responses that wait for a client which does not read its socket count towards
// `maxSessionMemory`, however large a flow-control window the client opened.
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
const head = Buffer.concat([field(":method", "GET"), field(":scheme", "http"), field(":path", "/"), field(":authority", "x")]);
const u32 = (value: number) => {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32BE(value);
  return bytes;
};

async function run(name: string, wide: boolean, together: boolean) {
  const STREAMS = 100;
  let handled = 0;
  const body = "x".repeat(1e6);
  const server = http2.createServer({ maxSessionMemory: 10, maxSessionRejectedStreams: 100000 }, (_, response) => {
    handled++;
    response.end(body);
  });
  server.on("sessionError", () => {});
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const socket = net.connect((server.address() as any).port, "127.0.0.1");
  socket.on("error", () => {});
  await new Promise<void>((connected) => socket.once("connect", () => connected()));
  socket.pause();
  const window = wide ? Buffer.concat([Buffer.from([0, 4]), u32(0x7fffffff)]) : undefined;
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0, window), frame(4, 1, 0)]));
  if (wide) socket.write(frame(8, 0, 0, u32(0x7fff0000 - 65535)));
  await new Promise((done) => setTimeout(done, 50));
  const heads = Array.from({ length: STREAMS }, (_, i) => frame(1, 5, 2 * i + 1, head));
  for (const part of together ? [Buffer.concat(heads)] : heads) {
    socket.write(part);
    await new Promise((done) => setTimeout(done, 10));
  }
  await new Promise((done) => setTimeout(done, 200));
  // 10 MB of memory, 1 MB for each response: far fewer than half get in.
  console.log(name, "some handled", handled > 0, "bounded", handled < STREAMS / 2);
  socket.destroy();
  server.close();
}

await run("default window", false, false);
await run("largest window", true, false);
await run("default window, one read", false, true);
await run("largest window, one read", true, true);
