// A finished stream leaves the signal it was given, and an abort error without a listener is handled.
import { getEventListeners } from "node:events";
import { addAbortSignal, Duplex, PassThrough, Readable, Writable } from "node:stream";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const controller = new AbortController();
const { signal } = controller;
const listeners = () => getEventListeners(signal, "abort").length;
const write = (_chunk: any, _encoding: any, callback: () => void) => callback();

for (const make of [
  () => addAbortSignal(signal, new Writable({ write })),
  () => new Writable({ write, signal }),
  () => new PassThrough({ signal }),
]) {
  const stream: any = make();
  const before = listeners();
  stream.end("x");
  stream.resume?.();
  await sleep(5);
  console.log("ended:", before, listeners());
}

const destroyed = addAbortSignal(signal, new Readable({ read() {} }));
destroyed.destroy();
await sleep(5);
console.log("destroyed:", listeners());

const kept = new Writable({ write, signal, autoDestroy: false });
kept.on("error", () => console.log("not called"));
kept.end();
await sleep(5);
console.log("finished, not destroyed:", listeners());

const half = new Duplex({ read() {}, write, signal });
half.end();
await sleep(5);
console.log("one side finished:", listeners(), half.destroyed);

controller.abort();
await sleep(5);
console.log("aborted:", half.destroyed, half.errored?.name, kept.destroyed, listeners());

for (let i = 0, other = new AbortController(); i < 20_000; i++) {
  addAbortSignal(other.signal, new Writable({ write })).end();
  if (i % 100 === 0) await new Promise((resolve) => setImmediate(resolve));
}
console.log("many streams of one signal");
