// Uploads of 300,000 bytes that a producer paces by write()'s result, 'drain'
// or the write callback, to a fast and to a slow server.
import http from "node:http";
import https from "node:https";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { createHash } from "node:crypto";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const bytes = Buffer.alloc(300000, "abcdefghijklmnopqrstuvwxyz0123456789+");
const sha1 = (b: Buffer) => createHash("sha1").update(b).digest("hex");
const source = () => {
  let i = 0;
  return new Readable({
    highWaterMark: 65536,
    read() {
      if (i >= bytes.length) return void this.push(null);
      this.push(bytes.subarray(i, (i += 30000)));
    },
  });
};
const drained = (r: any) => new Promise<void>((done) => r.once("drain", () => done()));
const ways: Record<string, (r: any) => any> = {
  end: (r) => r.end(bytes),
  pipe: (r) => source().pipe(r),
  pipeline: (r) => pipeline(source(), r).catch(() => {}),
  drain: async (r) => {
    for (let i = 0; i < bytes.length; i += 10000) if (!r.write(bytes.subarray(i, i + 10000))) await drained(r);
    r.end();
  },
  callbacks: async (r) => {
    for (let i = 0; i < bytes.length; i += 10000) await new Promise<void>((done) => r.write(bytes.subarray(i, i + 10000), () => done()));
    r.end();
  },
  oneWrite: async (r) => {
    const more = r.write(bytes);
    console.log("write returns", more, r.writableNeedDrain, r.writableHighWaterMark);
    if (!more) await drained(r);
    console.log("after drain", r.writableNeedDrain);
    r.end();
  },
};

for (const slow of [false, true]) {
  const server = http.createServer(async (req, res) => {
    const parts: Buffer[] = [];
    for await (const part of req) {
      parts.push(part as Buffer);
      if (slow) await wait(1);
    }
    const body = Buffer.concat(parts);
    res.end(`${body.length} ${sha1(body) === sha1(bytes)}`);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const name of Object.keys(ways)) {
    const answer = await new Promise((done) => {
      const r = http.request({ port: (server.address() as any).port, host: "127.0.0.1", method: "POST" }, (res) => {
        let text = "";
        res.on("data", (part) => (text += part));
        res.on("end", () => done(text));
      });
      ways[name](r);
    });
    console.log(slow ? "slow" : "fast", name, answer);
  }
  server.close();
}

// A request that was destroyed, or closed by a refused connection, emits no
// 'drain' and hands ERR_STREAM_DESTROYED to the callback of a later write().
const server = http.createServer(() => {});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const live = (server.address() as any).port;
const unused = http.createServer();
await new Promise<void>((done) => unused.listen(0, "127.0.0.1", done));
const dead = (unused.address() as any).port;
await new Promise((done) => unused.close(done));
for (const [name, module] of [["http", http], ["https", https]] as [string, any][]) {
  for (const refused of [false, true]) {
    const r = module.request({
      port: refused ? dead : live,
      host: "127.0.0.1",
      method: "POST",
      // Connects before end().
      headers: refused ? { expect: "100-continue" } : {},
    });
    const events: string[] = [];
    r.on("error", (error: any) => refused && events.push(error.code));
    r.on("drain", () => events.push("drain"));
    const closed = new Promise<void>((done) => r.on("close", done));
    if (refused) await closed;
    else r.destroy();
    const more = r.write(bytes, (error: any) => events.push(`callback ${error?.code}`));
    await closed;
    await wait(20);
    console.log(name, refused ? "refused" : "destroyed", more, events, r.writableNeedDrain);
  }
}
server.close();
