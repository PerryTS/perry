// Readable.from() asks its source for one chunk more than it handed out, and
// whoever reads next gets it, also in the tick of destroy().
import { Readable, Writable } from "node:stream";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
type Count = { asked: number; closed: number };
const length = 4;
const sources: Record<string, (count: Count) => any> = {
  "async generator"(count) {
    return (async function* () {
      try {
        for (let i = 0; i < length; i++) { count.asked++; yield "v" + i; }
        count.asked++;
      } finally { count.closed++; }
    })();
  },
  "sync generator"(count) {
    return (function* () {
      try {
        for (let i = 0; i < length; i++) { count.asked++; yield "v" + i; }
        count.asked++;
      } finally { count.closed++; }
    })();
  },
  "async iterator"(count) {
    let i = 0;
    const source: any = {
      [Symbol.asyncIterator]: () => source,
      next: async () => (count.asked++, i < length ? { value: "v" + i++, done: false } : { value: undefined, done: true }),
      return: async () => (count.closed++, { value: undefined, done: true }),
    };
    return source;
  },
  endless(count) {
    return (async function* () {
      try { for (let i = 0; ; i++) { count.asked++; yield "v" + i; } } finally { count.closed++; }
    })();
  },
};

const run = async (name: string, use: (stream: any, log: any[], count: Count) => any, options?: any) => {
  for (const kind of Object.keys(sources)) {
    const count = { asked: 0, closed: 0 };
    const log: any[] = [];
    const source = await sources[kind](count);
    const stream = Readable.from(source, options);
    stream.on("error", () => {});
    await use(stream, log, count);
    await wait(3);
    console.log(`${name}, ${kind}:`, log.join(), "asked", count.asked, "closed", count.closed);
    stream.destroy();
    await wait(1);
  }
};

const nextThenDestroy = async (stream: any, log: any[]) => {
  const iterator = stream[Symbol.asyncIterator]();
  log.push((await iterator.next()).value);
  await wait(3);
  const second = iterator.next();
  stream.destroy();
  log.push(await second.then((result: any) => result.value, (error: any) => error.code));
};

await run("nobody reads", () => {});
await run("next", async (stream, log) => {
  const iterator = stream[Symbol.asyncIterator]();
  for (let i = 0; i < 2; i++) { log.push((await iterator.next()).value); await wait(2); }
  log.push(stream.readableLength);
});
await run("next, then destroy", nextThenDestroy);
await run("next, then destroy, more ahead", nextThenDestroy, { highWaterMark: 3 });
await run("next, then read", async (stream, log) => {
  const iterator = stream[Symbol.asyncIterator]();
  log.push((await iterator.next()).value);
  await wait(2);
  log.push(stream.read());
  await wait(2);
  log.push((await iterator.next()).value);
});
await run("read", async (stream, log) => {
  stream.read();
  await wait(2);
  log.push(stream.read());
  await wait(2);
  log.push(stream.readableLength);
});
await run("data that pauses", async (stream, log) => {
  stream.on("data", (chunk: any) => { log.push(chunk); stream.pause(); });
  await wait(3);
  stream.resume();
});
await run("pipe into a full sink", (stream, log) => {
  stream.pipe(new Writable({ objectMode: true, highWaterMark: 1, write(chunk) { log.push(chunk); } }));
});
await run("break", async (stream, log) => {
  for await (const chunk of stream) { log.push(chunk); if (chunk === "v1") break; }
});

for (const at of [0, 1, 2]) {
  const log: any[] = [];
  const stream = Readable.from((async function* () {
    for (let i = 0; i < 4; i++) { if (i === at) throw new Error("failed at " + i); yield i; }
  })());
  try {
    for await (const chunk of stream) log.push(chunk);
  } catch (error: any) { log.push(error.message); }
  console.log("a source that fails:", log.join());
}
