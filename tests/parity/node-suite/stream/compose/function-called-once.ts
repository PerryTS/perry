// A function stage of compose() is called once, for the whole source, whether
// the chunks are there, come later, or are written to the composed stream.
import { compose, PassThrough, pipeline, Readable, Writable } from "node:stream";

const wait = (ms: number) => new Promise((ok) => setTimeout(ok, ms));
const late = async function* () {
  for (const x of ["a", "b", "c"]) {
    await wait(2);
    yield x;
  }
};

let calls = 0;
const count = async function* (source: any) {
  calls++;
  let i = 0;
  for await (const chunk of source) yield `${chunk}${i++}`;
  yield `end${i}`;
};
const read = async (name: string, stream: any) => {
  const out: string[] = [];
  for await (const chunk of stream) out.push(String(chunk));
  console.log(name, out.join(), "calls", calls);
  calls = 0;
};

await read("array", (Readable.from(["a", "b", "c"]) as any).compose(count));
await read("late", (Readable.from(late()) as any).compose(count));
await read("compose(source, fn)", (compose as any)(Readable.from(late()), count));
await read("compose(array, fn)", (compose as any)(["a", "b", "c"], count));
await read("two functions", (compose as any)(Readable.from(late()), count, count));
await read("chained", (Readable.from(late()) as any).compose(count).compose(count));
{
  const p = new PassThrough();
  setTimeout(() => {
    p.write("a");
    p.write("b");
    p.end("c");
  }, 3);
  await read("PassThrough written late", (p as any).compose(count));
}
{
  const r = new Readable({ read() {} });
  r.push("a");
  r.push("b");
  setTimeout(() => {
    r.push("c");
    r.push(null);
  }, 3);
  await read("Readable pushed late", (r as any).compose(count));
}
for (const stages of [[count], [count, count], [count, new PassThrough()], [new PassThrough(), count]]) {
  const composed = (compose as any)(...stages);
  composed.write("a");
  composed.write("b");
  setTimeout(() => composed.end("c"), 3);
  await read(`written, ${stages.length} stages`, composed);
}

// Lines that cross the chunks.
const lines = async function* (source: any) {
  let rest = "";
  for await (const chunk of source) {
    const parts = (rest + chunk).split("\n");
    rest = parts.pop()!;
    yield* parts;
  }
  if (rest) yield rest;
};
await read("lines", (Readable.from(["on", "e\ntw", "o\nthr", "ee\nfour"]) as any).compose(lines));

// A composed stream is a stage of pipeline().
const out: string[] = [];
await new Promise<void>((ok) =>
  pipeline(
    Readable.from(late()),
    (compose as any)(count, new PassThrough({ objectMode: true })),
    new Writable({
      objectMode: true,
      write(chunk, _encoding, callback) {
        out.push(String(chunk));
        callback();
      },
    }),
    (error: any) => {
      console.log("pipeline", error ? error.code : "ok", out.join(), "calls", calls);
      ok();
    },
  ),
);
