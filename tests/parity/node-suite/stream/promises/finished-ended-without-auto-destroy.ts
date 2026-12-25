// finished() of an ended Readable that nobody reads: with `autoDestroy: false`
// no 'close' is to come, so it does not wait for one.
import { Readable } from "node:stream";
import { finished } from "node:stream/promises";

const limit = (work: Promise<unknown>) =>
  Promise.race([
    work.then(() => "resolved", (error) => error.code),
    new Promise((resolve) => setTimeout(() => resolve("pending"), 50)),
  ]);

for (const autoDestroy of [true, false]) {
  for (const emitClose of [true, false]) {
    const stream = new Readable({ read() {}, autoDestroy, emitClose });
    stream.push(null);
    console.log({ autoDestroy, emitClose }, await limit(finished(stream)));
  }
}
process.exit(0);
