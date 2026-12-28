// The options of the promise form reach the stages: `signal` destroys them, `end` leaves the last one open.
import { PassThrough, Readable, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";

const open = new PassThrough();
let read = "";
open.on("data", (chunk) => (read += chunk));
await pipeline(Readable.from(["a", "b"]), open, { end: false });
console.log("end: false", open.writableEnded, open.destroyed);
open.end("c");
await new Promise((r) => open.on("close", r));
console.log(read);

for (const early of [true, false]) {
  const controller = new AbortController();
  if (early) controller.abort();
  const source = new Readable({ read() {} });
  const sink = new Writable({ write(_c, _e, callback) { callback(); } });
  const running = pipeline(source, sink, { signal: controller.signal });
  if (!early) setTimeout(() => controller.abort(), 5);
  await running.catch((error) => console.log("signal", error.name, error.code));
  console.log(source.destroyed, sink.destroyed);
}
