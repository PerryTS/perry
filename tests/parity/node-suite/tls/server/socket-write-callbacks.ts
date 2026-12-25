// What `write()`, `end()` and `destroy()` of an accepted socket report.
import * as fs from "node:fs";
import * as net from "node:net";
import * as tls from "node:tls";
import { once } from "node:events";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
// Unlike `once()`, does not fail with an error of the socket.
const closed = (socket: tls.TLSSocket) => new Promise<void>((done) => socket.on("close", () => done()));
const big = Buffer.alloc(3_000_000, "x");

type Log = (...parts: unknown[]) => void;
const outcome = (log: Log, name: string) => (error?: any) => log(name, error ? error.code : "sent");
const cases: [string, (socket: any, log: Log) => void, any?][] = [
  ["at once", (s, log) => s.write("hello", () => { log("cb", s.writableLength); s.end(); })],
  ["later", (s, log) => setTimeout(() => s.write("hello", "latin1", () => { log("cb"); s.end(); }), 30)],
  ["on data", (s, log) => s.on("data", (d: Buffer) => s.write(d, () => { log("cb"); s.end(); }))],
  ["encodings", (s, log) => { s.write("6162", "hex", () => log("hex")); s.end("Y2Q=", "base64", () => log("ended")); }],
  ["in a row", (s, log) => {
    for (const n of [1, 2, 3]) log(s.write(`${n}`, () => log("cb", n)));
    s.write("");
    s.write("", () => log("empty"));
    log(s.end(() => log("ended")) === s);
  }],
  ["finish", (s, log) => { s.on("finish", () => log("finish")); s.end("bye", () => log("ended")); }],
  ["drain", (s, log) => {
    s.on("drain", () => { log("drain", s.writableNeedDrain, s.writableLength); s.end(); });
    log(s.write(big, () => log("cb")), s.writableNeedDrain, s.writableLength);
  }],
  ["high water mark", (s, log) => {
    const chunk = Buffer.alloc(16_384);
    log([1, 2, 3, 4, 5].map(() => s.write(chunk)).join());
    s.on("drain", () => { log("drain"); s.end(); });
  }],
  ["slow reader", (s, log) => s.end(big, () => log("ended")), { slow: true }],
  ["destroy in the callback", (s, log) => s.write("hello", () => { log("cb", s.destroy() === s, s.destroyed); })],
  ["destroy before", (s, log) => {
    s.write(big, (error: any) => log("write", Boolean(error)));
    s.end((error: any) => log("end", Boolean(error)));
    s.destroy();
  }],
  ["destroy with an error", (s, log) => { s.on("error", (e: any) => log("error", e.message)); s.destroy(new Error("mine")); }],
  ["after the end", (s, log) => {
    s.on("error", (e: any) => log("error", e.code));
    s.end("bye");
    log(s.write("late", outcome(log, "late")));
  }],
  ["a chunk after the end", (s, log) => {
    s.on("error", () => {});
    s.end("bye");
    s.end("late", outcome(log, "late"));
  }],
  ["destroy with writes left", (s, log) => {
    for (const n of [1, 2]) s.write(big, (error: any) => log(n, Boolean(error), s.writableLength, s.writableNeedDrain));
    s.destroy();
    log(s.writableLength, s.writableNeedDrain);
  }],
  ["destroy and write in 'close'", (s, log) => {
    s.on("close", () => s.write("late", (error: any) => { outcome(log, "late")(error); s.write("later", outcome(log, "later")); }));
    s.destroy();
  }],
  ["length of the last chunk", (s, log) => {
    s.end(Buffer.alloc(131_072), () => log("ended", s.writableLength));
    log(s.writableLength, s.writableNeedDrain);
  }],
  ["end after 'finish'", (s, log) => { s.on("finish", () => s.end(outcome(log, "again"))); s.end("bye"); }],
  ["peer resets", (s, log) => {
    s.on("error", () => {});
    // More than the kernel can take before the reset.
    s.write(Buffer.alloc(30_000_000), (error: any) => log("cb", Boolean(error)));
  }, { reset: true }],
  ["error in the callback", (s) => s.write("hello", () => { setImmediate(() => s.end()); throw new Error("thrown"); })],
  ["error in a listener", (s, log) => {
    // Ends only now: the client's data may also come after the end was sent.
    s.on("data", () => { log("data"); s.end("bye", () => log("ended")); throw new Error("thrown by data"); });
    s.on("end", () => log("end"));
    s.on("close", () => { throw new Error("thrown by close"); });
  }],
];

process.on("uncaughtException", (error) => console.log("uncaught", error.message));
for (const [name, act, how = {}] of cases) {
  const lines: string[] = [];
  const log: Log = (...parts) => { lines.push(parts.join(" ")); };
  let accepted: Promise<void> | undefined;
  const server = tls.createServer({ key, cert }, (socket: any) => {
    accepted = closed(socket);
    socket.on("close", () => log("close"));
    // macOS can lose the reset of a socket closed with unsent data, in Node too:
    // the client would wait for ever.
    if (name.startsWith("destroy ")) socket.on("close", () => setTimeout(() => client.destroy(), 200));
    act(socket, log);
    // The end of the client is heard only by a socket that is read.
    socket.resume();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address() as any;
  // Between the two for the reset, which a socket under TLS cannot send.
  const relay = net.createServer((near) => {
    const far = net.connect(port, "127.0.0.1");
    near.on("error", () => {});
    far.on("error", () => {});
    near.pipe(far).pipe(near);
    setTimeout(() => far.resetAndDestroy(), 150);
  });
  if (how.reset) await once(relay.listen(0, "127.0.0.1"), "listening");
  const target = { host: "127.0.0.1", port: how.reset ? (relay.address() as any).port : port };
  const client: any = tls.connect({ ...target, rejectUnauthorized: false }, () => client.write("ask"));
  let got = 0;
  client.on("error", () => {});
  // Unread, so that a write of the server is still on its way at the reset.
  if (!how.reset) client.on("data", (d: Buffer) => {
    got += d.length;
    if (how.slow) { client.pause(); setTimeout(() => client.resume(), 1); }
  });
  if (how.reset) setTimeout(() => client.destroy(), 300);
  await closed(client);
  await accepted;
  server.close();
  await once(server, "close");
  if (how.reset) relay.close();
  await wait(10);
  // How much of it was sent, and read before the reset, is a race.
  if (how.reset || name.startsWith("destroy ") || name.endsWith("after the end")) got = -1;
  console.log(`${name}:`, lines.join(" | "), "| client", got);
}

// Many connections at once, each with its own callbacks.
let called = 0, received = 0;
const server = tls.createServer({ key, cert }, (socket) => {
  socket.resume();
  socket.write("a", () => { called++; socket.end("b", () => { called++; }); });
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
await Promise.all(Array.from({ length: 40 }, async () => {
  const client = tls.connect({ port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false });
  client.on("data", (d) => { received += d.length; });
  await closed(client);
}));
await wait(20);
console.log("many", called, received);
server.close();
