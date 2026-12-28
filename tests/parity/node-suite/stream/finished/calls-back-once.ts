// One callback for an error and a later abort, and a cleanup function that takes all listeners off.
import { finished, PassThrough } from "node:stream";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const failing = new PassThrough();
const later = new AbortController();
failing.on("error", () => {});
finished(failing, { signal: later.signal }, (error) => console.log("error", error?.message));
failing.emit("error", new Error("x"));
await wait(5);
later.abort();
await wait(5);

const aborted = AbortSignal.abort();
const waits = finished(new PassThrough(), { signal: aborted }, (error) => console.log("abort", error?.name));
console.log(typeof waits);
await wait(5);

const stream = new PassThrough();
const counts = () => ["end", "error", "close", "finish"].map((event) => stream.listenerCount(event)).join();
const cleanup = finished(stream, () => console.log("called after the cleanup"));
console.log(counts());
cleanup();
console.log(counts());
stream.resume();
stream.end();
await wait(5);
