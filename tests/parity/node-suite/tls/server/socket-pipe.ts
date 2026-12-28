import tls from "node:tls";
import net from "node:net";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { PassThrough, Writable } from "node:stream";

// An accepted socket pipes into any writable, itself included, and any readable
// pipes into it.
const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("./localhost-key.pem", fixture));
const cert = readFileSync(new URL("./localhost-cert.pem", fixture));
const host = "127.0.0.1";
const allowHalfOpen = true;

const body = Buffer.alloc(3 * 1024 * 1024);
for (let i = 0; i < body.length; i += 997) body[i] = i;
const digest = (reader: any) =>
  new Promise<string>((done) => {
    const hash = createHash("sha1");
    let length = 0;
    reader.on("data", (chunk: Buffer) => {
      length += chunk.length;
      hash.update(chunk);
    });
    reader.on("end", () => done(length + " " + hash.digest("hex")));
  });
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

const kinds: Record<string, any> = {
  tls: {
    serve: (accept: any) => tls.createServer({ key, cert, allowHalfOpen } as any, accept),
    connect: (port: number) =>
      tls.connect({ port, host, rejectUnauthorized: false, allowHalfOpen } as any),
  },
  net: {
    serve: (accept: any) => net.createServer({ allowHalfOpen }, accept),
    connect: (port: number) => net.connect({ port, host, allowHalfOpen }),
  },
};
const listen = (server: any) =>
  new Promise<number>((done) => server.listen(0, host, () => done(server.address().port)));
/** Give the accepted socket to `accept` until it says that it is done. */
async function accepted(client: (socket: any) => void, accept: (socket: any) => Promise<void>) {
  let done!: () => void;
  const finished = new Promise<void>((resolve) => (done = resolve));
  const server = kinds.tls.serve(async (socket: any) => {
    socket.on("error", () => {});
    await accept(socket);
    socket.destroy();
    done();
  });
  const socket = kinds.tls.connect(await listen(server));
  socket.on("error", () => {});
  socket.resume();
  client(socket);
  await finished;
  server.close();
}

const echo = kinds.tls.serve((socket: any) => socket.pipe(socket));
const client = kinds.tls.connect(await listen(echo));
client.end(body);
console.log("echo", await digest(client));
echo.close();

for (const [front, back] of [["tls", "tls"], ["tls", "net"], ["net", "tls"]]) {
  const target = kinds[back].serve((socket: any) => socket.pipe(socket));
  const port = await listen(target);
  const proxy = kinds[front].serve((socket: any) => {
    const upstream = kinds[back].connect(port);
    socket.pipe(upstream);
    upstream.pipe(socket);
  });
  const client = kinds[front].connect(await listen(proxy));
  client.end(body);
  console.log("proxy", front, back, await digest(client));
  proxy.close();
  target.close();
}

await accepted((socket) => socket.end(body), async (socket) => {
  let length = 0;
  let most = 0;
  const slow = new Writable({
    write(chunk, _encoding, callback) {
      length += chunk.length;
      most = Math.max(most, slow.writableLength);
      if (length % 262144 < chunk.length) setTimeout(callback, 1);
      else callback();
    },
  });
  socket.pause();
  socket.pipe(slow);
  await new Promise((finish) => slow.on("finish", finish));
  console.log("slow", length, most < 1048576);
});

await accepted(
  async (socket) => {
    socket.write("one ");
    await wait(80);
    socket.end("two");
  },
  async (socket) => {
    const dest = new PassThrough();
    let text = "";
    dest.on("data", (chunk) => (text += chunk));
    dest.on("pipe", (source) => console.log("pipe", source === socket));
    dest.on("unpipe", (source) => console.log("unpipe", source === socket));
    console.log(socket.pipe(dest) === dest, socket.listenerCount("data"));
    await wait(40);
    console.log(text, socket.unpipe(dest) === socket, socket.listenerCount("data"));
    console.log(dest.listenerCount("close"), dest.listenerCount("drain"), socket.isPaused());
    socket.pipe(dest, { end: false });
    await new Promise((end) => socket.on("end", end));
    await wait(5);
    console.log(text, dest.writableEnded);
  },
);

await accepted((socket) => socket.write("data"), async (socket) => {
  const fails = new Writable({ write: (_chunk, _encoding, done) => done(new Error("disk full")) });
  socket.pipe(fails);
  const error: any = await new Promise((failed) => fails.on("error", failed));
  await wait(10);
  console.log(error.message, socket.destroyed, socket.listenerCount("data"), socket.isPaused());
});

await accepted((socket) => socket.write("data"), async (socket) => {
  const dest = new PassThrough().resume();
  socket.pipe(dest);
  await wait(20);
  socket.destroy();
  await wait(20);
  console.log("destroyed", dest.writableEnded);
});

await accepted(
  async (socket) => {
    socket.write("one");
    await wait(80);
    socket.write("two");
  },
  async (socket) => {
    let text = "";
    const leaves: Writable = new Writable({ highWaterMark: 1, write: () => void socket.unpipe(leaves) });
    socket.pipe(leaves);
    socket.pipe(new Writable({ write: (chunk, _encoding, done) => done(void (text += chunk)) }));
    await wait(160);
    console.log("unpiped in its write()", text, socket.isPaused());
  },
);

await accepted((socket) => socket.write("data"), async (socket) => {
  const dest = new PassThrough().resume();
  socket.pipe(dest);
  await wait(20);
  socket.destroy();
  await wait(20);
  const uncaught = new Promise<Error>((caught) => process.once("uncaughtException", caught));
  dest.destroy(new Error("late"));
  console.log("nobody hears", (await Promise.race([uncaught, wait(500)]))?.message);
});
