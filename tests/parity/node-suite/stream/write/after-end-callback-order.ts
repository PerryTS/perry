import { PassThrough, Writable, Transform, Duplex } from "node:stream";
import { createHash, createSecretKey } from "node:crypto";
// A write after end() returns first, then calls its callback, then emits
// 'error' and closes; `finish` is cancelled unless a `_final` completed.
const noop = (_c: any, _e: any, cb: any) => cb();
const settle = () => new Promise((r) => setImmediate(r));
function probe(name: string, s: any): void {
  s.on("error", (e: any) => console.log(name, "error", e.code, e.message, s.destroyed));
  s.on("close", () => console.log(name, "close"));
  s.on("finish", () => console.log(name, "finish"));
  s.end();
  const ret = s.write("x", (e: any) => console.log(name, "cb", e?.code, s.destroyed));
  console.log(name, "ret", ret, s.writableLength, s.destroyed);
}
const streams: [string, () => any][] = [
  ["passthrough", () => new PassThrough()],
  ["writable", () => new Writable({ write: noop })],
  ["final", () => new Writable({ write: noop, final: (cb) => cb() })],
  ["duplex", () => new Duplex({ read() {}, write: noop })],
  ["transform", () => new Transform({ transform: (c, _e, cb) => cb(null, c) })],
  ["hash", () => createHash("sha256")],
  ["no autoDestroy", () => new Writable({ autoDestroy: false, write: noop })],
];
async function main(): Promise<void> {
  const first = new PassThrough();
  first.on("error", (e: any) => console.log("sync error", e.code));
  first.end();
  first.write("x", "utf8", (e: any) => console.log("sync cb", e?.code));
  console.log("after write");
  await settle();
  for (const [name, make] of streams) {
    probe(name, make());
    await settle();
  }
  // A finished stream is destroyed: the callback runs, no 'error' follows.
  const done = new Writable({ write: noop });
  done.on("error", () => console.log("unexpected error"));
  done.end();
  await new Promise((r) => done.on("close", r));
  done.write("x", (e: any) => console.log("finished cb", e?.code));
  // Two writes: two callbacks, one 'error'.
  const two = new PassThrough();
  two.on("error", (e: any) => console.log("two error", e.code));
  two.end();
  two.write("a", (e: any) => console.log("two cb a", e?.code));
  two.write("b", (e: any) => console.log("two cb b", e?.code));
  await settle();
  // The chunk is checked before the state of the stream.
  const ended = new PassThrough();
  ended.end();
  const key: any = createSecretKey(Buffer.from("0123456789abcdef"));
  for (const [name, chunk] of [["null", null], ["number", 5], ["key", key]] as const) {
    try {
      ended.write(chunk);
    } catch (e: any) {
      console.log(name, e.code);
    }
  }
  // destroy() after end() cancels `finish` the same way, with one `close`.
  const gone = new Writable({ write: noop });
  gone.on("finish", () => console.log("unexpected finish"));
  gone.on("close", () => console.log("destroyed close"));
  gone.end((e: any) => console.log("end cb", e?.code));
  gone.destroy();
  await settle();
}
main();
