// A Transform that ends its output while its source still has data loses the
// rest: pipeline() reports the push behind the end.
import { PassThrough, pipeline, Readable, Transform, Writable } from "node:stream";
import { pipeline as pipelinePromise } from "node:stream/promises";

const source = (count: number) => Readable.from(Array.from({ length: count }, () => Buffer.alloc(100)));

function sink() {
  const state = { got: 0, stream: null as any };
  state.stream = new Writable({ write(chunk, _encoding, callback) { state.got += chunk.length; callback(); } });
  return state;
}

function endsEarly() {
  let first = true;
  return new Transform({
    transform(chunk, _encoding, callback) {
      if (!first) return callback(null, chunk);
      first = false;
      this.push(chunk);
      this.push(null);
      callback();
    },
  });
}

async function run(name: string, count: number, middle: any) {
  const from = source(count);
  const to = sink();
  const result = await new Promise((resolve) =>
    pipeline(from, middle, to.stream, (error: any) => resolve(error ? `${error.name} ${error.code}` : "success")));
  console.log(name, result, to.got, from.destroyed, to.stream.destroyed);
}

await run("one chunk:", 1, endsEarly());
await run("five chunks:", 5, endsEarly());
await run("two ends:", 5, new Transform({
  transform(chunk, _encoding, callback) { this.push(chunk); this.push(null); callback(); },
}));
await run("end in flush:", 5, new Transform({
  transform(chunk, _encoding, callback) { callback(null, chunk); },
  flush(callback) { this.push(null); callback(); },
}));

const to = sink();
await pipelinePromise(source(5), endsEarly(), to.stream).then(
  () => console.log("promise: resolves", to.got),
  (error: any) => console.log("promise: rejects", error.code, to.got),
);

// The last stage has finished, the middle one still takes data.
async function open(name: string, act: (from: any, middle: any) => void) {
  const from = new Readable({ read() {} });
  const middle = endsEarly();
  const to = sink();
  const log: string[] = [];
  to.stream.on("finish", () => log.push("finish"));
  pipeline(from, middle, to.stream, (error: any) => log.push(error ? error.code ?? error.message : "success"));
  from.push("a");
  await new Promise((resolve) => setTimeout(resolve, 20));
  log.push("then");
  act(from, middle);
  await new Promise((resolve) => setTimeout(resolve, 20));
  console.log(name, log.join(" "), from.destroyed, middle.destroyed);
}
await open("nothing:", () => {});
await open("middle destroyed:", (_from, middle) => middle.destroy());
await open("middle fails:", (_from, middle) => middle.destroy(new Error("middle")));
await open("source destroyed:", (from) => from.destroy());
await open("source ends:", (from) => from.push(null));
await open("source goes on:", (from) => from.push("b"));

// The program ends the last stage while the middle one is full: that one never
// finishes, and pipeline() does not wait for it.
for (const ends of [false, true]) {
  let left = 6;
  const from = new Readable({ read() { if (left-- > 0) this.push(Buffer.alloc(1000)); else if (ends) this.push(null); } });
  const middle = new PassThrough({ highWaterMark: 1000 });
  let writes = 0;
  const last = new Writable({
    highWaterMark: 1000,
    write(_chunk, _encoding, callback) {
      if (++writes > 1) return setTimeout(callback, 1);
      setImmediate(() => { this.end(); setTimeout(callback, 1); });
    },
  });
  const result = await new Promise((resolve) => {
    const timer = setTimeout(resolve, 500, "never settled");
    pipeline(from, middle, last, (error: any) => { clearTimeout(timer); resolve(error ? error.code : "success"); });
  });
  console.log("last stage ended:", result, from.destroyed, middle.destroyed);
}

// A function stage can leave the stream it reads: nothing waits for that one.
// The stages behind the function are waited for.
async function* one(input: any) { for await (const chunk of input) { yield chunk; break; } }
async function* all(input: any) { for await (const chunk of input) yield chunk; }
function readSource() {
  let left = 5;
  return new Readable({ read() { this.push(left-- > 0 ? Buffer.alloc(100) : null); } });
}
async function withFunction(name: string, ...stages: any[]) {
  return withSource(name, readSource(), ...stages);
}
async function withSource(name: string, ...stages: any[]) {
  const to = sink();
  const result = await new Promise((resolve) => {
    const timer = setTimeout(resolve, 500, "never settled");
    (pipeline as any)(...stages, to.stream, (error: any) => { clearTimeout(timer); resolve(error ? error.code : "success"); });
  });
  console.log(name, result, to.got);
}
await withFunction("function leaves its stream:", new PassThrough(), one);
await withFunction("early end behind a function:", all, endsEarly());
await withFunction("function in front of a whole stage:", all, new PassThrough());
await withSource("early end behind a generator source:", async function* () { yield* source(5); }, endsEarly());
await withSource("early end behind an array:", source(5), all, endsEarly());
await withSource("early end in the middle:", source(5), all, endsEarly(), new PassThrough());
