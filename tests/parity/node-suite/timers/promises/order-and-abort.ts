// The promise timers keep their place among the callback ones, and an aborted
// one is gone: it neither keeps the program alive nor runs.
import { getEventListeners } from "node:events";
import { scheduler, setImmediate as immediate, setInterval as interval, setTimeout as wait } from "node:timers/promises";
import { promisify } from "node:util";

const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

const forms: Record<string, [(run: () => void) => unknown, () => Promise<unknown>]> = {
  setImmediate: [(run) => setImmediate(run), () => immediate("x")],
  "promisify(setImmediate)": [(run) => setImmediate(run), () => (promisify(setImmediate) as any)("x")],
  "scheduler.yield": [(run) => setImmediate(run), () => scheduler.yield()],
  setTimeout: [(run) => setTimeout(run, 2), () => wait(2)],
  "scheduler.wait": [(run) => setTimeout(run, 2), () => scheduler.wait(2)],
  setInterval: [(run) => setTimeout(run, 2), () => (interval(2, undefined, { ref: false }) as any).next()],
};
for (const [name, [callback, promise]] of Object.entries(forms)) {
  const order: string[] = [];
  callback(() => order.push("cb1"));
  promise().then(() => { order.push("promise"); queueMicrotask(() => order.push("microtask")); });
  callback(() => { order.push("cb2"); process.nextTick(() => order.push("tick")); });
  promise().then(() => order.push("promise2"));
  callback(() => order.push("cb3"));
  await settle();
  console.log(name + ":", order.join(" "));
}

{
  const order: string[] = [];
  setImmediate(() => {
    order.push("outer");
    immediate().then(() => order.push("promise"));
    setImmediate(() => order.push("inner"));
    process.nextTick(() => order.push("tick"));
  });
  setImmediate(() => order.push("same turn"));
  await settle();
  console.log("inside an immediate:", order.join(" "));
}

const values = { undefined: undefined, number: 1, object: { a: 1 }, array: [1, "b"] };
for (const [name, value] of Object.entries(values)) {
  console.log("value", name, await immediate(value), await wait(1, value));
}
console.log(await immediate(Promise.resolve("inner promise")));

// Abort: a pending one, one of several, and one that is over.
for (const [name, start] of Object.entries({
  setTimeout: (signal: AbortSignal) => wait(5, "v", { signal }),
  setImmediate: (signal: AbortSignal) => immediate("v", { signal }),
  "scheduler.wait": (signal: AbortSignal) => scheduler.wait(5, { signal }),
  setInterval: (signal: AbortSignal) => (interval(5, "v", { signal }) as any).next(),
})) {
  const controller = new AbortController();
  const kept = new AbortController();
  const log: string[] = [];
  const watch = (label: string, promise: Promise<any>) =>
    promise.then(() => log.push(label + " ok"), (error) => log.push(label + " " + error.name + " " + error.code));
  watch("a", start(controller.signal));
  watch("b", start(kept.signal));
  watch("c", start(controller.signal));
  controller.abort(new Error("reason"));
  await settle();
  kept.abort();
  await settle();
  console.log(name + ":", log.join(", "));
}

// A wait that is over leaves nothing on the signal.
{
  const { signal } = new AbortController();
  for (let i = 0; i < 3; i++) { await wait(1, undefined, { signal }); await immediate(undefined, { signal }); }
  console.log("listeners left:", getEventListeners(signal, "abort").length);
}
{
  const controller = new AbortController();
  const { signal } = controller;
  const pending = [wait(4000, "v", { signal }), immediate("v", { signal }), scheduler.wait(4000, { signal })];
  controller.abort();
  await Promise.allSettled(pending);
  await settle();
  console.log("listeners left by an abort:", getEventListeners(signal, "abort").length);
}

// The program ends now, not when the aborted timers would have run.
{
  const controller = new AbortController();
  const { signal } = controller;
  const pending = [wait(4000, "v", { signal }), scheduler.wait(4000, { signal }), (promisify(setTimeout) as any)(4000, "v", { signal }), (interval(4000, "v", { signal }) as any).next()];
  wait(4000, "never", { ref: false }).then(console.log);
  controller.abort();
  console.log((await Promise.allSettled(pending)).map((result: any) => result.reason.name).join(" "));
  const from = Date.now();
  process.on("exit", () => console.log("ends at once:", Date.now() - from < 2000));
}
