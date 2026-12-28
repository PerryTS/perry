// What a function stage of compose() does to its composed stream when it
// throws, returns early, never reads, or answers with a promise.
import { compose, finished, PassThrough, pipeline, Readable, Writable } from "node:stream";

const wait = (ms: number) => new Promise((ok) => setTimeout(ok, ms));
const late = async function* () {
  for (const x of ["a", "b", "c"]) {
    await wait(2);
    yield x;
  }
};
const closed = (stream: any) =>
  stream.closed ? undefined : new Promise<void>((ok) => stream.once("close", ok));
const code = (error: any) => (error ? (error.code ?? error.message) : "ok");
const watch = async (name: string, start: () => any, source?: any) => {
  const log: string[] = [];
  let stream: any;
  try {
    stream = start();
  } catch (error: any) {
    console.log(name, "throws", error.code ?? error.message);
    return;
  }
  stream.on("error", (error: any) => log.push(`error ${code(error)}`));
  stream.on("end", () => log.push("end"));
  stream.on("finish", () => log.push("finish"));
  stream.on("close", () => log.push("close"));
  stream.on("data", (chunk: any) => log.push(String(chunk)));
  if (source) {
    await Promise.all([stream, source].map(closed));
  } else {
    // Its writable side stays open when the function returns early: no 'close'.
    await Promise.race([closed(stream), new Promise((ok) => stream.on("end", ok))]);
    await wait(5);
  }
  console.log(name, log.join(), "|", stream.readable, stream.writable, stream.destroyed, source?.destroyed);
};

const throwing = async function* (source: any) {
  for await (const chunk of source) {
    if (String(chunk) === "b") throw new Error("bad b");
    yield chunk;
  }
};
const first = async function* (source: any) {
  for await (const chunk of source) {
    yield chunk;
    return;
  }
};
const blind = async function* (_source: any) {
  yield "x";
  yield "y";
};
const cases: [string, any][] = [
  ["throws", throwing],
  ["returns early", first],
  ["never reads", blind],
  [
    "throws at once",
    () => {
      throw new Error("at once");
    },
  ],
  ["returns a number", () => 1],
  ["returns nothing", () => {}],
];
for (const [name, fn] of cases) {
  const source = Readable.from(late());
  await watch(`${name}, last`, () => (compose as any)(source, fn), source);
  const middle = Readable.from(late());
  await watch(`${name}, middle`, () => (compose as any)(middle, fn, new PassThrough({ objectMode: true })), middle);
  await watch(`${name}, written`, () => {
    const composed = (compose as any)(fn, new PassThrough({ objectMode: true }));
    composed.write("a");
    composed.write("b");
    composed.end("c");
    return composed;
  });
}

// An async function as the last stage: the composed stream has nothing to read.
const seen: string[] = [];
const collect = async (source: any) => {
  for await (const chunk of source) seen.push(String(chunk));
  await wait(3);
  seen.push("done");
};
{
  const composed = (compose as any)(new PassThrough({ objectMode: true }), collect);
  console.log("async last", composed.readable, composed.writable);
  composed.write("a");
  composed.end("b");
  await new Promise<void>((ok) =>
    composed.on("finish", () => {
      console.log("async last finish", seen.splice(0).join());
      ok();
    }),
  );
}
await new Promise<void>((ok) =>
  pipeline(Readable.from(late()), (compose as any)(new PassThrough({ objectMode: true }), collect), (error: any) => {
    console.log("async last in pipeline", code(error), seen.splice(0).join());
    ok();
  }),
);
await new Promise<void>((ok) => {
  const composed = (compose as any)(new PassThrough({ objectMode: true }), async (source: any) => {
    for await (const _ of source) throw new Error("async bad");
  });
  finished(composed, (error: any) => {
    console.log("async last throws", code(error));
    ok();
  });
  composed.end("a");
});
await new Promise<void>((ok) => {
  const source = Readable.from(late());
  pipeline(source, (compose as any)(new PassThrough({ objectMode: true }), async () => {}), (error: any) => {
    console.log("async last never reads", code(error), source.destroyed);
    ok();
  });
});
await new Promise<void>((ok) => {
  const composed = (compose as any)(async (source: any) => {
    for await (const _ of source);
    return "value";
  });
  finished(composed, (error: any) => {
    console.log("async returns a value", code(error));
    ok();
  });
  composed.end("a");
});

// A sink that fails ends the composed stream and its source.
{
  const source = Readable.from(late());
  const composed = (source as any).compose(async function* (s: any) {
    yield* s;
  });
  const sink = new Writable({
    write(_chunk, _encoding, callback) {
      callback(new Error("sink"));
    },
  });
  await new Promise<void>((ok) => pipeline(composed, sink, (error: any) => (console.log("sink", code(error)), ok())));
  await Promise.all([source, composed, sink].map(closed));
  console.log("sink", source.destroyed, composed.destroyed, sink.destroyed);
}
