// finished() of the readable side waits until the data is read, and { cleanup: true } of the
// promise form takes its listeners off before it settles.
import { PassThrough, finished } from "node:stream";
import * as sp from "node:stream/promises";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

const unread = new PassThrough();
unread.end("x");
await wait(5);
let calls = 0;
finished(unread, { writable: false }, () => calls++);
await wait(5);
console.log("calls before the data is read", calls);
unread.resume();
await wait(5);
console.log("calls after the data is read", calls);

const counts = (s: any) => ["end", "finish", "error", "close"].map((event) => s.listenerCount(event)).join();
for (const cleanup of [true, false]) {
  for (const how of ["done before", "ends", "fails", "aborts"]) {
    const stream = new PassThrough();
    const abort = new AbortController();
    if (how === "done before") { stream.resume(); stream.end("x"); await wait(5); }
    const done = sp.finished(stream, { cleanup, signal: abort.signal } as any);
    if (how === "ends") { stream.resume(); stream.end("x"); }
    if (how === "fails") stream.destroy(new Error("own"));
    if (how === "aborts") abort.abort();
    const result = await done.then(() => "ok", (error) => error.message);
    console.log(cleanup, how, result, counts(stream));
  }
}
