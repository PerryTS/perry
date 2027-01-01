import http2 from "node:http2";
import net from "node:net";

// Requests above `maxConcurrentStreams` are refused one by one as long as the
// client has not acknowledged the limit. The second one above
// `maxSessionInvalidFrames` ends the session. Raw frames, because node's own
// client keeps to the limit.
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

async function run(name: string, options: any, requests: number, reads = true) {
  const told: string[] = [];
  const server = http2.createServer({ settings: { maxConcurrentStreams: 2 }, ...options });
  let streams = 0;
  server.on("stream", (stream) => {
    streams++;
    stream.on("error", () => {});
  });
  const closed = new Promise<void>((done) => {
    server.on("session", (session) => {
      session.on("error", (error: any) => told.push(`session error ${error.name}, destroyed ${session.destroyed}`));
      session.on("close", () => {
        told.push("session close");
        done();
      });
    });
  });
  server.on("sessionError", (error: any) => told.push(`sessionError ${error.code} ${error.errno} ${error.message}`));
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  let refused = 0;
  let pong = false;
  let open = true;
  const goaway: string[] = [];
  let input = Buffer.alloc(0);
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    let at = 0;
    while (input.length - at >= 9 && input.length - at >= 9 + input.readUIntBE(at, 3)) {
      if (input[at + 3] === 3 && input.readUInt32BE(at + 9) === 7) refused++;
      if (input[at + 3] === 6) pong = true;
      if (input[at + 3] === 7) goaway.push(`${input.readUInt32BE(at + 9)}/${input.readUInt32BE(at + 13)}`);
      at += 9 + input.readUIntBE(at, 3);
    }
    input = input.subarray(at);
  });
  socket.on("error", () => {});
  socket.on("close", () => (open = false));
  // The SETTINGS of the server stay without an acknowledgement.
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0)]));
  await wait(50);
  if (!reads) socket.pause();
  let id = 1;
  for (let sent = 0; sent < requests && open; ) {
    const some: Buffer[] = [];
    for (; some.length < 1000 && sent < requests; sent++, id += 2) some.push(frame(1, 4, id, head));
    if (!socket.write(Buffer.concat(some))) {
      await new Promise<void>((done) => {
        socket.once("drain", done);
        socket.once("close", () => done());
      });
    }
  }
  if (reads) {
    if (open) socket.write(frame(6, 0, 0, Buffer.alloc(8)));
    for (let i = 0; i < 400 && !pong && open; i++) await wait(5);
    console.log(name, "open", open, "streams", streams, "refused", refused, "goaway", goaway.join());
    socket.destroy();
  } else {
    await closed;
    console.log(name, "streams", streams);
  }
  await closed;
  for (const line of told) console.log(" ", line);
  socket.destroy();
  await new Promise<void>((done) => server.close(() => done()));
}

for (const value of [-1, 1.5, NaN, 2 ** 32, "5", null, undefined, 0, 2 ** 32 - 1]) {
  try {
    http2.createServer({ maxSessionInvalidFrames: value as any });
    console.log("option", value, "taken");
  } catch (error: any) {
    console.log("option", value, error.name, error.code, error.message);
  }
}
await run("1001 refused", {}, 1003);
await run("1002 refused", {}, 1004);
await run("own limit", { maxSessionInvalidFrames: 8 }, 11);
await run("above the own limit", { maxSessionInvalidFrames: 8 }, 12);
await run("limit of zero", { maxSessionInvalidFrames: 0 }, 4);
await run("higher limit", { maxSessionInvalidFrames: 2000 }, 1500);
await run("unread", {}, 200_000, false);
