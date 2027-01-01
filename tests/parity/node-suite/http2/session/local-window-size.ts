import http2 from "node:http2";
import net from "node:net";

// setLocalWindowSize() tells the peer of a larger window of the connection, and
// makes it smaller by what the peer does not get back.
const frame = (type: number, flags: number, stream: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
};
const shown = (session: any) => {
  const { effectiveLocalWindowSize, effectiveRecvDataLength, localWindowSize } = session.state;
  return `${effectiveLocalWindowSize} ${effectiveRecvDataLength} ${localWindowSize}`;
};

const server = http2.createServer({ settings: { initialWindowSize: 1_000_000 } });
const opened = new Promise<any>((done) => server.on("session", done));
server.on("stream", (stream) => {
  stream.on("error", () => {});
  stream.resume();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const peer = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
const updates: number[] = [];
let pong = () => {};
let input = Buffer.alloc(0);
peer.on("error", () => {});
peer.on("data", (data: Buffer) => {
  input = Buffer.concat([input, data]);
  while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
    const end = 9 + input.readUIntBE(0, 3);
    if (input[3] === 8 && input.readUInt32BE(5) === 0) updates.push(input.readUInt32BE(9));
    if (input[3] === 6) pong();
    input = input.subarray(end);
  }
});
const roundTrip = (...frames: Buffer[]) =>
  new Promise<void>((done) => {
    pong = () => setTimeout(done, 20);
    peer.write(Buffer.concat([...frames, frame(6, 0, 0, Buffer.alloc(8))]));
  });
// POST / with a body.
const head = Buffer.from([0x83, 0x84, 0x86, 0x41, 0x01, 0x61]);
await roundTrip(Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0), frame(1, 4, 1, head));
const session = await opened;
console.log("first", shown(session));
for (const size of [150_000, 150_000, 100_000, 120_000, 20_000]) {
  console.log(size, session.setLocalWindowSize(size), shown(session));
  await roundTrip();
  console.log("  updates", updates.splice(0).join());
}
const data = (bytes: number) => frame(0, 0, 1, Buffer.alloc(bytes));
for (const bytes of [16_000, 16_000]) {
  for (let i = 0; i < 4; i++) await roundTrip(data(bytes));
  console.log("sent", bytes * 4, shown(session), "updates", updates.splice(0).join());
}
await roundTrip(data(4_000));
console.log("sent 4000", shown(session), "updates", updates.splice(0).join());
session.setLocalWindowSize(6_000);
await roundTrip();
console.log("smaller", shown(session), "updates", updates.splice(0).join());

for (const bad of [-1, 1.5, NaN, 2 ** 31, "5", undefined]) {
  try {
    session.setLocalWindowSize(bad);
  } catch (error: any) {
    console.log(error.name, error.code, error.message);
  }
}
session.destroy();
try {
  session.setLocalWindowSize(1);
} catch (error: any) {
  console.log(error.name, error.code, error.message);
}
peer.destroy();
const early: any = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
for (const size of [-1, 5]) {
  try {
    early.setLocalWindowSize(size);
  } catch (error: any) {
    console.log("not connected", error.name, error.code, error.message);
  }
}
early.destroy();
server.close();
