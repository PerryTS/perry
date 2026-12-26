// map, filter, flatMap, take and drop of a stream whose data comes later.
import { PassThrough, Readable } from "node:stream";

const later = (values: any[]) => {
  const source = new Readable({ objectMode: true, read() {} });
  let next = 0;
  const timer = setInterval(() => {
    if (next < values.length) source.push(values[next++]);
    else {
      source.push(null);
      clearInterval(timer);
    }
  }, 2);
  return source;
};
const show = async (name: string, stream: AsyncIterable<any>) => {
  const chunks: any[] = [];
  try {
    for await (const chunk of stream) chunks.push(chunk);
    console.log(name, JSON.stringify(chunks));
  } catch (error: any) {
    console.log(name, JSON.stringify(chunks), error.name, error.code, error.message);
  }
};

await show("map", later([1, 2, 3]).map((x) => x * 2));
await show("filter", later([1, 2, 3]).filter((x) => x % 2));
await show("flatMap", later([1, 2, 3]).flatMap((x) => [x, x]));
await show("flatMap generator", later([1, 2]).flatMap(async function* (x: number) { yield x; yield -x; }));
await show("take", later([1, 2, 3]).take(2));
await show("take all", later([1, 2]).take(9));
await show("drop", later([1, 2, 3]).drop(1));
await show("chain", later([1, 2, 3, 4]).map((x) => x * 2).filter((x) => x > 2).take(2));
await show("slow", later([1, 2, 3]).map(async (x) => {
  await new Promise((resolve) => setTimeout(resolve, 5 - x));
  return x + 1;
}, { concurrency: 2 }));
await show("throws", later([1, 2, 3]).map((x) => {
  if (x === 2) throw new Error("boom");
  return x;
}));
await show("rejects", later([1, 2, 3]).filter(async (x) => {
  if (x === 2) throw new Error("boom");
  return true;
}));
await show("null", later([1, 2, 3]).map((x) => (x === 2 ? null : x)));

const failing = new Readable({ objectMode: true, read() {} });
const mapped = failing.map((x) => x);
failing.push(1);
setTimeout(() => failing.destroy(new Error("source failed")), 5);
await show("source error", mapped);

const pushed = new Readable({ objectMode: true, read() {} });
const reading = show("read before the pushes", pushed.map((x) => x + 1));
await null;
pushed.push(1);
pushed.push(2);
pushed.push(null);
await reading;

// The source is read as far as the result is.
let made = 0;
const endless = Readable.from((function* () { while (true) yield made++; })());
await show("endless", endless.map((x) => x * 3).take(3));
console.log("made", made < 40, "destroyed", endless.destroyed);
const untouched = later([1]);
untouched.map((x) => x);
console.log("flowing", untouched.readableFlowing, "listeners", untouched.listenerCount("data"));

const pass = new PassThrough();
const lengths = pass.map((chunk: Buffer) => chunk.length);
lengths.on("data", (length) => console.log("data", length));
const ended = new Promise((resolve) => lengths.on("end", resolve));
setTimeout(() => pass.write("abc"), 2);
setTimeout(() => pass.end("de"), 6);
await ended;

const aborted = new AbortController();
const stuck = new Readable({ objectMode: true, read() {} });
setTimeout(() => aborted.abort(), 2);
setTimeout(() => stuck.push(1), 6);
await show("abort", stuck.map((x) => x, { signal: aborted.signal }));

// The arguments, which node checks at the call.
const refused = (name: string, call: (stream: any) => unknown) => {
  try {
    call(new Readable({ read() {} }));
    console.log(name, "accepted");
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
refused("no function", (stream) => stream.map(1));
refused("concurrency", (stream) => stream.filter(() => true, { concurrency: 0 }));
refused("options", (stream) => stream.flatMap(() => [], 1));
refused("signal", (stream) => stream.map(() => 1, { signal: 1 }));
refused("negative", (stream) => stream.take(-1));
refused("not a number", (stream) => stream.drop(NaN));
