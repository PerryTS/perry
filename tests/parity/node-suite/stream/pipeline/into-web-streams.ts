// pipeline() into and through web streams: each chunk arrives as it comes, and a
// slow sink holds the source back.
import { PassThrough, Readable, pipeline } from "node:stream";
import { pipeline as pipelinePromise } from "node:stream/promises";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
let made = 0;
let written = 0;
let ahead = 0;
let log: string[] = [];
const numbers = async function* (count = 5) {
  for (let i = 0; i < count; i++) { made++; ahead = Math.max(ahead, made - written); yield `${i}`; }
};
const mark = async function* (source: any) { for await (const chunk of source) yield chunk + "!"; };
const sink = (delay = 0, failsAt = -1) => new WritableStream({
  async write(chunk) {
    if (written === failsAt) throw new Error("sink failed");
    if (delay) await wait(delay);
    written++;
    if (written < 7) log.push(`${chunk}`);
  },
  close() { log.push("close"); },
  abort(reason) { log.push("abort: " + reason?.message); },
});
const change = () => new TransformStream({ transform(chunk, controller) { controller.enqueue(chunk + "t"); } });
const run = async (name: string, stages: () => any[]) => {
  made = written = ahead = 0;
  log = [];
  const all = stages();
  const result = await new Promise<string>((resolve) => {
    const last = (pipeline as any)(...all, (error: any) => resolve(error ? error.message : "ok"));
    if (last !== all.at(-1)) log.push("another stream");
  });
  console.log(`${name}:`, result, log.join());
};
await run("function", () => [Readable.from(numbers()), mark, sink()]);
await run("two functions", () => [Readable.from(numbers()), mark, mark, sink()]);
await run("source function", () => [() => numbers(), sink()]);
await run("no function", () => [Readable.from(numbers()), sink()]);
await run("iterator", () => [numbers(), sink()]);
await run("array", () => [["x", "y"], mark, sink()]);
await run("function and transform", () => [Readable.from(numbers()), mark, new PassThrough({ objectMode: true }), sink()]);
await run("web transform", () => [Readable.from(numbers()), mark, change(), sink()]);
await run("web source", () => [
  new ReadableStream({ start(controller) { controller.enqueue("a"); controller.enqueue("b"); controller.close(); } }),
  mark,
  sink(),
]);
await run("stage fails", () => [
  Readable.from(numbers()),
  async function* (source: any) { for await (const chunk of source) { if (chunk === "2") throw new Error("stage failed"); yield chunk; } },
  sink(),
]);
await run("sink fails", () => [Readable.from(numbers()), mark, sink(0, 2)]);
await run("slow sink", () => [Readable.from(numbers(40)), mark, sink(1)]);
console.log("made", made, "held back:", ahead < 8);

made = written = ahead = 0;
log = [];
const abort = new AbortController();
setTimeout(() => abort.abort(), 20);
await pipelinePromise(Readable.from(numbers(Infinity)), mark, sink(1), { signal: abort.signal })
  .catch((error) => console.log("endless source:", error.name, "held back:", ahead < 8, log.slice(0, 3).join()));
made = written = 0;
log = [];
await pipelinePromise(Readable.from(numbers(3)), mark, sink() as any, { end: false });
console.log("end: false:", log.join());
process.exit();
