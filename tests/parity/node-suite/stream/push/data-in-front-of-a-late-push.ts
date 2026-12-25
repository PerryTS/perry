// A push() behind the end fails the stream, and takes no data in front of the
// end with it. An `emit('error')` of the program is no failure of the stream.
import { PassThrough, Readable, Transform, Writable } from "node:stream";

async function run(name: string, stream: any, act: (log: string[]) => void) {
  const log: string[] = [];
  for (const event of ["end", "finish", "close"]) stream.on(event, () => log.push(event));
  stream.on("error", (error: any) => log.push(error.code ?? error.message));
  act(log);
  await new Promise((resolve) => setTimeout(resolve, 20));
  console.log(name + ":", log.join());
}
const flow = (stream: any) => (log: string[]) => stream.on("data", (chunk: any) => log.push("" + chunk));
const pushAll = (stream: any, chunks: any[]) => { for (const chunk of chunks) stream.push(chunk); };

const sync = new Readable({ read() { pushAll(this, ["a", "b", null, "c"]); } });
await run("in one read()", sync, flow(sync));
const later = new Readable({ read() { setTimeout(() => pushAll(this, ["a", "b", null, "c"]), 1); } });
await run("from a timer", later, flow(later));
const held = new Readable({ read() {} });
await run("from a data listener", held, (log) => {
  pushAll(held, ["a", "b", null]);
  held.on("data", (chunk) => { log.push("" + chunk); held.push("c"); });
});
const kept = new Readable({ autoDestroy: false, read() {} });
await run("without autoDestroy", kept, (log) => { pushAll(kept, [null, "a"]); flow(kept)(log); });
const both = new Transform({ autoDestroy: false, transform(_chunk, _encoding, callback) { callback(); } });
await run("end() behind an error", both, () => { both.resume(); pushAll(both, [null, "a"]); both.end(); });
const told = new Readable({ autoDestroy: false, read() {} });
await run("push() behind an emitted error", told, () => { told.push(null); told.emit("error", new Error("mine")); told.push("a"); });
const writable = (): any => new Writable({ autoDestroy: false, write(_chunk, _encoding, callback) { callback(); } });
const sink = writable();
await run("pipe() behind an emitted error", sink, () => { sink.emit("error", new Error("mine")); sink.pipe(new PassThrough()); });
