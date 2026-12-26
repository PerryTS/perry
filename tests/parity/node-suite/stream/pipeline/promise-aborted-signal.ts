// A signal rejects the promise form, whatever the source is: one that was
// aborted before the call, and one that aborts while the source runs.
import { Readable, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";

const run = async (name: string, source: any, early: boolean) => {
  const controller = new AbortController();
  if (early) controller.abort();
  else setTimeout(() => controller.abort(), 20);
  const sink = new Writable({ write(_c, _e, callback) { callback(); } });
  try {
    await pipeline(source, sink, { signal: controller.signal });
    console.log(name, "resolved");
  } catch (error: any) {
    console.log(name, "rejected", error.name);
  }
};
const web = new ReadableStream({ start(c) { c.enqueue("a"); c.close(); } });
let left = 60;
const slow = new ReadableStream({
  async pull(c) {
    await new Promise((resolve) => setTimeout(resolve, 5));
    c.enqueue("a");
    if (--left === 0) c.close();
  },
});
await run("node stream", Readable.from(["a"]), true);
await run("empty node stream", Readable.from([]), true);
await run("array", ["a"], true);
await run("web stream", web, true);
await run("node stream, later", new Readable({ read() {} }), false);
await run("web stream, later", slow, false);
