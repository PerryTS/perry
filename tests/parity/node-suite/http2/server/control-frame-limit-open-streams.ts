import http2 from "node:http2";
import net from "node:net";

// A session that ends at the limit of its acknowledgements ends each of its
// open streams once: one that nobody reads, one that answers and one that is read.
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
const request = (stream: number, path: string, ends: boolean) =>
  frame(
    1,
    ends ? 5 : 4,
    stream,
    Buffer.concat([field(":method", "POST"), field(":scheme", "http"), field(":path", path), field(":authority", "x")]),
  );
const settings = frame(4, 0, 0);
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

const told: Record<string, string[]> = {};
const server = http2.createServer();
server.on("stream", (stream, headers) => {
  const path = headers[":path"] as string;
  const lines = (told[path] = [] as string[]);
  for (const event of ["aborted", "error", "close"]) {
    stream.on(event, (error: any) => lines.push(error?.message ? `${event} ${error.errno}` : event));
  }
  if (path === "/answers") {
    stream.respond();
    stream.write("part");
  }
  if (path === "/reads") stream.resume();
});
const session: string[] = [];
const closed = new Promise<void>((done) => {
  server.on("session", (opened) => {
    opened.on("error", (error: any) => session.push(`error ${error.errno}`));
    opened.on("close", () => {
      session.push("close");
      done();
    });
  });
});
server.on("sessionError", (error: any) => session.push(`sessionError ${error.errno}`));
await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
socket.on("error", () => {});
socket.resume();
socket.write(
  Buffer.concat([
    Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"),
    settings,
    frame(4, 1, 0),
    request(1, "/waits", false),
    request(3, "/answers", true),
    request(5, "/reads", false),
  ]),
);
while (Object.keys(told).length < 3) await wait(5);
await wait(20);
socket.write(Buffer.concat(Array(1001).fill(settings)));
await closed;
await wait(50);
for (const path of Object.keys(told).sort()) console.log(path, told[path].join(", "));
console.log("session", session.join(", "));
server.close();
