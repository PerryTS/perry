// A stream that a listener of 'finish' destroys emits 'close' once.
import { Duplex, PassThrough, Readable, Writable } from "node:stream";
import { setTimeout as wait } from "node:timers/promises";

async function run(name: string, stream: any, feed: (stream: any) => void, error?: Error) {
  const log: string[] = [];
  stream.on("finish", () => {
    log.push("finish");
    stream.destroy(error);
  });
  stream.on("error", (e: Error) => log.push("error " + e.message));
  stream.on("close", () => log.push("close"));
  feed(stream);
  await wait(20);
  console.log(name, log.join());
}
const write = (_chunk: any, _encoding: any, callback: () => void) => callback();
await run("piped", new Writable({ write }), (s) => Readable.from(["a"]).pipe(s));
await run("ended", new Writable({ write }), (s) => s.end("a"));
await run("with an error", new Writable({ write }), (s) => s.end("a"), new Error("late"));
await run("no autoDestroy", new Writable({ write, autoDestroy: false }), (s) => s.end("a"));
await run("own _destroy", new Writable({ write, destroy: (e, done) => setImmediate(done, e) }), (s) => s.end("a"));
await run("duplex", new Duplex({ write, read() {} }), (s) => s.end("a"));
await run("pass through", new PassThrough(), (s) => s.end("a"));
