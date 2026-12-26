// destroy() and an AbortSignal while the stages of a composed stream run.
import { addAbortSignal, compose, finished, PassThrough, pipeline, Readable, Transform, Writable } from "node:stream";

const wait = (ms: number) => new Promise((ok) => setTimeout(ok, ms));
const ticks = async function* () {
  for (let i = 0; i < 200; i++) {
    await wait(1);
    yield `${i}`;
  }
};
const same = async function* (source: any) {
  for await (const chunk of source) yield chunk;
};
const code = (error: any) => (error ? (error.code ?? error.message) : "ok");

for (const make of [() => same, () => new PassThrough()] as (() => any)[]) {
  for (const reason of [undefined, new Error("cut")]) {
    const stage = make();
    const name = `${typeof stage} ${reason?.message}`;
    const source = Readable.from(ticks());
    const tail = new PassThrough();
    const composed = (compose as any)(source, stage, tail);
    const log: string[] = [];
    for (const event of ["error", "end", "close"]) {
      composed.on(event, (error: any) => log.push(event + (error ? code(error) : "")));
    }
    composed.once("data", () => composed.destroy(reason));
    await new Promise<void>((ok) => finished(composed, (error: any) => (log.push(`finished ${code(error)}`), ok())));
    await wait(20);
    console.log(name, log.join(), source.destroyed, tail.destroyed, composed.destroyed);
  }
}
{
  const controller = new AbortController();
  const source = Readable.from(ticks());
  const composed = addAbortSignal(controller.signal, (source as any).compose(same));
  let error: any;
  try {
    for await (const _ of composed) controller.abort();
  } catch (e) {
    error = e;
  }
  await wait(20);
  console.log("signal", error?.name, source.destroyed, composed.destroyed);
}
{
  // Nothing was read yet, and nothing ever is.
  const source = Readable.from(ticks());
  const composed = (source as any).compose(same);
  composed.on("error", (error: any) => console.log("unread", code(error)));
  composed.destroy();
  await wait(20);
  console.log("unread", source.destroyed, composed.destroyed);
}
{
  const composed = (compose as any)(new PassThrough(), same);
  composed.on("error", (error: any) => console.log("written", code(error)));
  composed.write("a", (error: any) => console.log("written a", code(error)));
  composed.on("data", () => composed.destroy());
  await wait(20);
  console.log("written", composed.destroyed);
}
{
  // A stage that fails takes the source and the composed stream with it.
  const source = Readable.from(ticks());
  const bad = new Transform({
    transform(chunk, _encoding, callback) {
      callback(String(chunk) === "3" ? new Error("three") : null, chunk);
    },
  });
  const composed = (compose as any)(source, same, bad);
  const sink = new Writable({
    write(_chunk, _encoding, callback) {
      callback();
    },
  });
  await new Promise<void>((ok) => pipeline(composed, sink, (error: any) => (console.log("stage", code(error)), ok())));
  await wait(20);
  console.log("stage", source.destroyed, composed.destroyed, sink.destroyed);
}
{
  // Slow readers hold the source back.
  let made = 0;
  const source = Readable.from(
    (function* () {
      while (true) yield Buffer.alloc(1024, made++ & 255);
    })(),
  );
  const composed = (source as any).compose(same);
  await wait(20);
  console.log("held", made < 200);
  composed.on("error", () => {});
  composed.destroy();
}
{
  // Leaving the loop destroys the composed stream, and nobody has to hear that.
  const source = Readable.from(ticks());
  const composed = (source as any).compose(same);
  for await (const chunk of composed) {
    console.log("left at", String(chunk));
    break;
  }
  await wait(20);
  console.log("left", source.destroyed, composed.destroyed, composed.errored?.name);
}
