import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as net from "node:net";
import * as os from "node:os";
import * as path from "node:path";
import * as tls from "node:tls";

// A client that does not read gets several big files and asks for many small
// ones. The files stay on the disk meanwhile, and all arrive once it reads.
const FILES = 16;
const SIZE = 8_000_000;
const SMALL = 2000;
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "h2-"));
const big = path.join(dir, "big");
const small = path.join(dir, "small");
fs.writeFileSync(big, Buffer.alloc(SIZE, 7));
fs.writeFileSync(small, "0123456789");
const fixture = new URL("../../tls/fixtures/", import.meta.url);
const key = fs.readFileSync(new URL("localhost-key.pem", fixture));
const cert = fs.readFileSync(new URL("localhost-cert.pem", fixture));
const frame = (type: number, flags: number, id: number, body: Uint8Array) => {
  const out = Buffer.alloc(9 + body.length);
  out.writeUIntBE(body.length, 0, 3);
  out[3] = type;
  out[4] = flags;
  out.writeUInt32BE(id, 5);
  out.set(body, 9);
  return out;
};
const request = (id: number, name: string) => {
  const head = [0x82, 0x86, 0x04, name.length, ...Buffer.from(name), 0x01, 1, 0x61];
  return frame(1, 5, id, Buffer.from(head));
};
for (const secure of [false, true]) {
  const settings = { maxConcurrentStreams: FILES + SMALL };
  const server: any = secure ? http2.createSecureServer({ key, cert, settings }) : http2.createServer({ settings });
  server.on("sessionError", () => {});
  server.on("stream", (stream: any, headers: any) => {
    stream.on("error", () => {});
    stream.respondWithFile(headers[":path"] === "/big" ? big : small);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const socket: any = secure
    ? tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false, ALPNProtocols: ["h2"] })
    : net.connect(port, "127.0.0.1");
  socket.on("error", () => {});
  await new Promise((resolve) => socket.once(secure ? "secureConnect" : "connect", resolve));
  socket.pause();
  socket.write("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
  // The windows of the streams and of the connection are open wide.
  socket.write(frame(4, 0, 0, Buffer.from([0, 4, 0x7f, 0xff, 0xff, 0xff])));
  socket.write(frame(8, 0, 0, Buffer.from([0x7f, 0, 0, 0])));
  const before = process.memoryUsage().rss;
  let id = 1;
  for (let i = 0; i < FILES; i++, id += 2) socket.write(request(id, "/big"));
  await new Promise((resolve) => setTimeout(resolve, 200));
  for (let sent = 0; sent < SMALL; sent += 20) {
    for (let i = 0; i < 20; i++, id += 2) socket.write(request(id, "/s"));
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  await new Promise((resolve) => setTimeout(resolve, 300));
  const grown = process.memoryUsage().rss - before;
  console.log(secure ? "tls" : "tcp", "memory stays", grown < 64_000_000);
  // Every stream ends, with exactly its own bytes.
  const lengths = new Map<number, number>();
  const ended = new Set<number>();
  let rest = Buffer.alloc(0);
  let resets = 0;
  const all = await new Promise<boolean>((resolve) => {
    const limit = setTimeout(() => resolve(false), 60_000);
    socket.on("data", (data: Buffer) => {
      rest = rest.length ? Buffer.concat([rest, data]) : data;
      while (rest.length >= 9 && rest.length >= 9 + rest.readUIntBE(0, 3)) {
        const length = rest.readUIntBE(0, 3);
        const stream = rest.readUInt32BE(5);
        if (rest[3] === 0) lengths.set(stream, (lengths.get(stream) ?? 0) + length);
        if (rest[3] === 3) resets++;
        if (rest[3] < 2 && rest[4] & 1) ended.add(stream);
        rest = rest.subarray(9 + length);
      }
      if (ended.size === FILES + SMALL) {
        clearTimeout(limit);
        resolve(true);
      }
    });
    socket.resume();
  });
  let whole = 0;
  for (const [stream, length] of lengths) {
    if (length === (stream < FILES * 2 ? SIZE : 10)) whole++;
  }
  console.log("all files arrive", all, whole === FILES + SMALL, resets);
  const closed = new Promise((resolve) => server.close(resolve));
  socket.end();
  await closed;
}
fs.rmSync(dir, { recursive: true });
