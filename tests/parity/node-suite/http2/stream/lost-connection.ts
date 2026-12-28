// What a server stream and its session report when the client resets the
// connection, closes it, or resets the stream.
import * as http2 from "node:http2";
import * as net from "node:net";
import { finished } from "node:stream";
import { once } from "node:events";

const code = (error: any) => (error ? error.code ?? error.message : "ok");
let log: string[] = [];
const server = http2.createServer();
server.on("sessionError", (error) => log.push("sessionError " + code(error)));
server.on("session", (session) => session.on("error", (error) => log.push("session error " + code(error))));
server.on("stream", (stream) => {
  stream.on("error", (error) => log.push("error " + code(error)));
  stream.on("close", () => log.push("close " + stream.rstCode));
  finished(stream, (error) => log.push("finished " + code(error)));
  stream.resume();
  stream.respond();
  stream.write("a");
});
await once(server.listen(0, "127.0.0.1"), "listening");
const port = (server.address() as any).port;

const frame = (type: number, flags: number, id: number, body: Buffer) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(body.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(id, 5);
  return Buffer.concat([head, body]);
};
const field = (name: string, value: string) =>
  Buffer.concat([Buffer.from([0, name.length]), Buffer.from(name), Buffer.from([value.length]), Buffer.from(value)]);
const request = Buffer.concat([field(":method", "POST"), field(":path", "/"), field(":scheme", "http"), field(":authority", "a")]);
const reset = (reason: number) => (socket: net.Socket) => {
  const body = Buffer.alloc(4);
  body.writeUInt32BE(reason);
  socket.write(frame(3, 0, 1, body));
  setTimeout(() => socket.destroy(), 40);
};

const cases: [string, (socket: net.Socket) => void][] = [
  ["connection reset", (socket) => socket.resetAndDestroy()],
  ["connection closed", (socket) => socket.destroy()],
  ["stream reset 0", reset(0)],
  ["stream reset 2", reset(2)],
  ["stream reset 8", reset(8)],
];
for (const [name, act] of cases) {
  const socket = net.connect(port, "127.0.0.1");
  socket.on("error", () => {});
  socket.resume();
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0, Buffer.alloc(0)), frame(1, 4, 1, request)]));
  await new Promise((resolve) => setTimeout(resolve, 60));
  act(socket);
  await once(socket, "close");
  await new Promise((resolve) => setTimeout(resolve, 80));
  console.log(name, "|", log.join("; "));
  log = [];
}
server.close();
