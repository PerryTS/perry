import http2 from "node:http2";
import net from "node:net";

// A session holds at most 1000 acknowledgements of PING and SETTINGS that wait
// to be sent. Raw frames, because node's own client sends neither in numbers.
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
const request = frame(
  1,
  5,
  1,
  Buffer.concat([field(":method", "GET"), field(":scheme", "http"), field(":path", "/"), field(":authority", "x")]),
);
const ping = frame(6, 0, 0, Buffer.alloc(8));
const settings = frame(4, 0, 0);
const windowUpdate = frame(8, 0, 0, Buffer.from([0, 0, 0, 1]));
const priority = frame(2, 0, 3, Buffer.from([0, 0, 0, 0, 1]));
const unknown = frame(0x42, 0, 0);
const times = (count: number, bytes: Buffer) => Buffer.concat(Array(count).fill(bytes));
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const describe = (error: any) => `${error.name} ${error.code} ${error.errno} ${error.message}`;

async function run(name: string, drive: (socket: net.Socket) => Promise<void>, reads = true, counts = reads) {
  const told: string[] = [];
  const server = http2.createServer((_, response) => response.end("answer"));
  const closed = new Promise<void>((done) => {
    server.on("session", (session) => {
      session.on("error", (error) => told.push(`session error ${describe(error)}, destroyed ${session.destroyed}`));
      session.on("close", () => {
        told.push("session close");
        done();
      });
    });
  });
  server.on("sessionError", (error, session) => {
    told.push(`sessionError ${(error as any).errno} ${typeof session}`);
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.setNoDelay(true);
  const acks = { ping: 0, settings: 0 };
  const goaway: string[] = [];
  let answered = false;
  let input = Buffer.alloc(0);
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    let at = 0;
    while (input.length - at >= 9 && input.length - at >= 9 + input.readUIntBE(at, 3)) {
      const end = at + 9 + input.readUIntBE(at, 3);
      if (input[at + 3] === 0) answered = true;
      if (input[at + 3] === 6) acks.ping++;
      if (input[at + 3] === 4 && input[at + 4] === 1) acks.settings++;
      if (input[at + 3] === 7) goaway.push(`${input.readUInt32BE(at + 9)}/${input.readUInt32BE(at + 13)}`);
      at = end;
    }
    input = input.subarray(at);
  });
  socket.on("error", () => {});
  const gone = new Promise<void>((done) => socket.on("close", () => done()));
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), settings, frame(4, 1, 0)]));
  while (acks.settings === 0 && !socket.destroyed) await wait(5);
  acks.settings = 0;
  if (!reads) socket.pause();
  await drive(socket);
  if (!socket.destroyed) socket.write(request);
  for (let i = 0; i < 1000 && !answered && !socket.destroyed; i++) await wait(5);
  if (answered) socket.destroy();
  await Promise.all([gone, closed]);
  if (counts) console.log(name, "answered", answered, "acks", acks.ping, acks.settings, "goaway", goaway.join());
  else console.log(name, "answered", answered);
  for (const line of told) console.log(" ", line);
  await new Promise<void>((done) => server.close(() => done()));
}

const send = (bytes: Buffer) => async (socket: net.Socket) => {
  socket.write(bytes);
  await wait(50);
};

await run("900 pings", send(times(900, ping)));
await run("1000 settings", send(times(1000, settings)));
await run("1001 settings", send(times(1001, settings)));
await run("500 pings, 500 settings", send(Buffer.concat([times(500, ping), times(500, settings)])));
await run("500 pings, 501 settings", send(Buffer.concat([times(500, ping), times(501, settings)])));
// A frame that is wrong gets no acknowledgement. Perry still sends those before it.
await run("1000 settings, a PING of no bytes", send(Buffer.concat([times(1000, settings), frame(6, 0, 0)])), true, false);
await run("window updates", send(times(5000, windowUpdate)));
await run("priorities", send(times(5000, priority)));
await run("unknown frames", send(times(5000, unknown)));

const unread = (one: Buffer) => async (socket: net.Socket) => {
  const thousand = times(1000, one);
  for (let i = 0; i < 1000 && !socket.destroyed; i++) {
    if (socket.write(thousand)) continue;
    await new Promise<void>((done) => {
      socket.once("drain", done);
      socket.once("close", () => done());
    });
  }
};
await run("unread pings", unread(ping), false);
await run("unread settings", unread(settings), false);
