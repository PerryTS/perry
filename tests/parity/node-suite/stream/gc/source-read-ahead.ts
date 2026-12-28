// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=18502 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1
// Collections that move the source, its chunks and the read that waits.
import { PassThrough, Readable, Writable, pipeline } from "node:stream";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const text = (i: number) => ["chunk", i].join("-");
const sources: Record<string, () => any> = {
  async: () => (async function* () { for (let i = 0; i < 4; i++) { if (i === 2) await wait(1); yield { text: text(i) }; } })(),
  sync: () => (function* () { for (let i = 0; i < 4; i++) yield { text: text(i) }; })(),
  promises: () => (function* () { for (let i = 0; i < 4; i++) yield Promise.resolve({ text: text(i) }); })(),
  array: () => [0, 1, 2, 3].map((i) => ({ text: text(i) })),
};
for (const kind of Object.keys(sources)) {
  const seen: string[] = [];
  for await (const chunk of Readable.from(sources[kind]())) seen.push(chunk.text);
  await new Promise((resolve) => Readable.from(sources[kind]()).on("data", (chunk) => seen.push(chunk.text)).on("end", resolve));
  const stream = Readable.from(sources[kind]());
  const iterator = stream[Symbol.asyncIterator]();
  seen.push((await iterator.next()).value.text);
  await wait(1);
  const second = iterator.next();
  stream.destroy();
  seen.push((await second).value.text);
  console.log(kind, seen.join());
}
const pass = new PassThrough();
pass.write(text(1));
pass.resume();
pass.pipe(new Writable({ write(chunk, _encoding, callback) { console.log("pipe", `${chunk}`); callback(); } }));
pass.end(text(2));
await wait(2);
const written: string[] = [];
await new Promise<void>((resolve) => pipeline(
  Readable.from(sources.async()),
  async function* (source: any) { for await (const chunk of source) yield chunk.text; },
  new WritableStream({ write(chunk) { written.push(chunk); } }) as any,
  (error: any) => { console.log("web", error ?? "ok", written.join()); resolve(); },
));
