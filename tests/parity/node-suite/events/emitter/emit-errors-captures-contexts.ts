// 'error' without a listener, the monitor, captured rejections, and the async
// context a listener runs in.
import { EventEmitter, errorMonitor } from "node:events";
import { AsyncLocalStorage, AsyncResource, createHook } from "node:async_hooks";

function attempt(label: string, f: () => unknown) {
  try {
    console.log(label, f());
  } catch (err: any) {
    console.log(label, "threw", err?.name, err?.code, err?.message ?? err);
  }
}
{
  const e = new EventEmitter();
  attempt("bare", () => e.emit("error", new TypeError("boom")));
  attempt("text", () => e.emit("error", "text"));
  attempt("nothing", () => e.emit("error"));
  e.on(errorMonitor, (err) => console.log("monitor", err.message));
  attempt("monitored", () => e.emit("error", new Error("seen")));
  e.on("error", (err) => console.log("handler", err.message));
  attempt("handled", () => e.emit("error", new Error("one")));
  e.on("error", (err) => console.log("second", err.message));
  attempt("handled twice", () => e.emit("error", new Error("two")));
}
const storage = new AsyncLocalStorage<string>();
{
  const e = new EventEmitter();
  e.on("x", () => console.log("store", storage.getStore()));
  e.on("x", () => storage.run("inner", () => console.log("store", storage.getStore())));
  storage.run("a", () => e.emit("x"));
  storage.run("b", () => {
    e.emit("x");
    setTimeout(() => e.emit("x"), 1);
  });
  e.emit("x");
  const r = storage.run("resource", () => new AsyncResource("R"));
  r.runInAsyncScope(() => e.emit("x"));
}
{
  let inits = 0;
  const hook = createHook({ init: () => void inits++ }).enable();
  const e = new EventEmitter();
  e.on("x", () => {});
  e.on("x", () => {});
  for (let i = 0; i < 10; i++) e.emit("x", i);
  hook.disable();
  console.log("inits", inits);
}
{
  const e = new EventEmitter({ captureRejections: true });
  e.on("x", async () => {
    throw new Error("async one");
  });
  e.on("x", async (v) => {
    if (v) throw new Error("async two");
  });
  e.on("error", (err) => console.log("captured", err.message));
  e.emit("x", 1);
  const own = new EventEmitter({ captureRejections: true });
  (own as any)[Symbol.for("nodejs.rejection")] = (err: Error, name: string, ...args: any[]) =>
    console.log("own", err.message, name, args.join());
  own.on("x", async () => {
    throw new Error("to the method");
  });
  own.emit("x", 1, 2);
}
{
  // Garbage in a listener while the list and the arguments are in use.
  const e = new EventEmitter();
  let total = 0;
  for (let k = 0; k < 3; k++) {
    e.on("x", (o: { v: number }, s: string) => {
      const junk = [];
      for (let i = 0; i < 200; i++) junk.push({ i, s: s + i });
      total += o.v + junk.length + s.length;
    });
  }
  for (let i = 0; i < 50; i++) e.emit("x", { v: i }, "s" + i);
  console.log(total);
}
