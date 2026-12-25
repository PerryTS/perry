// finished() of a stream that is closed already settles, in the callback form
// and in the promise form: no event is to come that it could wait for.
import { Duplex, Readable, Writable, finished } from "node:stream";
import { finished as finishedPromise } from "node:stream/promises";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const limit = (work: Promise<unknown>) => Promise.race([work, wait(100).then(() => "pending")]);

const readable = (options = {}) => new Readable({ read() {}, ...options });
const streams: Record<string, () => any> = {
  destroyed: () => readable().destroy(),
  "destroyed, emitClose false": () => readable({ emitClose: false }).destroy(),
  "destroyed, autoDestroy false": () => readable({ autoDestroy: false }).destroy(),
  "destroyed with a chunk": () => {
    const stream = readable();
    stream.push("a");
    return stream.destroy();
  },
  "destroyed at its unread end": () => {
    const stream = readable();
    stream.push(null);
    return stream.destroy();
  },
  failed: () => readable().on("error", () => {}).destroy(new Error("boom")),
  ended: () => {
    const stream = readable();
    stream.push("a");
    stream.push(null);
    return stream.resume();
  },
};
const settled = (error: any) => (error ? (error.code ?? error.message) : "done");

for (const [name, make] of Object.entries(streams)) {
  const [one, two] = [make(), make()];
  await wait(10);
  const callback = new Promise((resolve) => finished(one, (error) => resolve(settled(error))));
  const promise = finishedPromise(two).then(() => "done", settled);
  console.log(name, one.closed, await limit(callback), await limit(promise));
}

const failing = readable().on("error", () => {}).destroy(new Error("still to come"));
console.log(await limit(finishedPromise(failing).then(() => "done", settled)));

const write = (_chunk: unknown, _encoding: unknown, callback: () => void) => callback();
const hold = () => {};
const writables: Record<string, () => any> = {
  destroyed: () => new Writable({ write }).destroy(),
  "ended and destroyed": () => new Writable({ write }).end().destroy(),
  "ended with a chunk and destroyed": () => new Writable({ write }).end("a").destroy(),
  "destroyed while it writes": () => new Writable({ write: hold }).end("a").destroy(),
  "duplex, both sides ended and destroyed": () => {
    const stream = new Duplex({ read() {}, write });
    stream.push(null);
    return stream.end().destroy();
  },
  "duplex, one side ended and destroyed": () => new Duplex({ read() {}, write }).end().destroy(),
};
for (const [name, make] of Object.entries(writables)) {
  const stream = make();
  await wait(10);
  console.log(name, await limit(finishedPromise(stream).then(() => "done", settled)));
  if (!(stream instanceof Duplex)) continue;
  const callback = new Promise((resolve) => finished(stream, (error) => resolve(settled(error))));
  console.log(name, "callback", await limit(callback));
}

// `_destroy` calls back without the error that destroy() was given.
const drop = (_error: unknown, callback: () => void) => callback();
const dropping: Record<string, any> = {
  "writable, finished": new Writable({ autoDestroy: false, write, destroy: drop }).end("a"),
  readable: readable({ destroy: drop }),
};
await wait(10);
for (const [name, stream] of Object.entries(dropping)) {
  stream.destroy(new Error("dropped"));
  await wait(10);
  console.log(name, await limit(finishedPromise(stream).then(() => "done", settled)));
}
