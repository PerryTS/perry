import { Transform, Writable } from "node:stream";

// destroy() while `final` or `flush` has not called back: the end() callback
// gets the error, and a late callback of theirs emits no 'finish'.
const late = (callback: (error?: Error | null) => void) => {
  setTimeout(callback, 10);
};
const lateError = (callback: (error?: Error | null) => void) => {
  setTimeout(() => callback(new Error("late")), 10);
};
const write = (_chunk: unknown, _encoding: string, callback: () => void) => callback();

async function run(name: string, stream: Writable, error?: Error) {
  const log: string[] = [];
  stream.on("finish", () => log.push("finish"));
  stream.on("error", (e) => log.push(`error ${e.message}`));
  stream.on("close", () => log.push("close"));
  stream.end("a", (e?: Error | null) => log.push(`end callback ${e ? e.message : "no error"}`));
  await new Promise((resolve) => setImmediate(resolve));
  stream.destroy(error);
  log.push(`errored ${stream.errored?.message}`);
  await new Promise((resolve) => setTimeout(resolve, 40));
  console.log(`${name}: ${log.join(", ")}, writableFinished ${stream.writableFinished}`);
}

await run("final", new Writable({ write, final: late }), new Error("boom"));
await run("final, no error", new Writable({ write, final: late }));
await run("final fails later", new Writable({ write, final: lateError }), new Error("boom"));
await run("final never calls back", new Writable({ write, final() {} }), new Error("boom"));
await run("final, no autoDestroy", new Writable({ write, final: late, autoDestroy: false }), new Error("boom"));
await run("transform final", new Transform({ transform: write, final: late }).resume(), new Error("boom"));
await run("flush", new Transform({ transform: write, flush: late }).resume(), new Error("boom"));
await run("flush, no error", new Transform({ transform: write, flush: late }).resume());
await run("flush never calls back", new Transform({ transform: write, flush() {} }).resume(), new Error("boom"));

// Nothing destroys these: the end() callback comes once, before 'finish'.
async function complete(name: string, stream: Writable, ...chunks: string[]) {
  const log: string[] = [];
  stream.on("finish", () => log.push("finish"));
  for (const chunk of chunks) stream.write(chunk, () => log.push("written"));
  stream.end("last", (e?: Error | null) => log.push(`end callback ${e ? e.message : "no error"}`));
  await new Promise((resolve) => stream.on("close", resolve));
  console.log(`${name}: ${log.join(", ")}`);
}
const slowWrite = (_chunk: unknown, _encoding: string, callback: () => void) => {
  setTimeout(callback, 1);
};
await complete("final completes", new Writable({ write, final: late }), "a", "b");
await complete("final completes, slow writes", new Writable({ write: slowWrite, final: late }), "a", "b");
await complete("flush completes", new Transform({ transform: write, flush: late }).resume(), "a", "b");
await complete("flush completes, slow writes", new Transform({ transform: slowWrite, flush: late }).resume(), "a", "b");
await complete("transform final completes", new Transform({ transform: slowWrite, final: late }).resume(), "a", "b");
