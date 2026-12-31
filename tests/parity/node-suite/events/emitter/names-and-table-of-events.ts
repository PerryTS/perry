// The table of an emitter's listeners is an ordinary object that a program can
// read, replace and change; each name goes in as an ordinary property does.
import { AsyncLocalStorage } from "node:async_hooks";
import { EventEmitter, errorMonitor } from "node:events";

const symbol = Symbol("event");
const names: (string | symbol)[] = ["x", "", "0", "12", "#x", "constructor", "a much longer name of an event", "ñandú", symbol, errorMonitor];
for (const way of ["on", "once", "prependListener"] as const) {
  const e = new EventEmitter();
  for (const name of names) e[way](name, (v) => console.log(way, String(name), v));
  console.log(e.eventNames().map(String).join("|"), (e as any)._eventsCount);
  for (const name of names) console.log(e.emit(name, 1), e.listenerCount(name));
  for (const name of names) e.removeAllListeners(name);
  for (const name of [...names].reverse()) e[way](name, () => {});
  console.log(e.eventNames().map(String).join("|"), (e as any)._eventsCount);
}
{
  const e = new EventEmitter();
  for (let i = 0; i < 40; i++) e.once("n" + (i % 20), () => {});
  console.log(e.eventNames().length, e.listenerCount("n7"), Object.keys((e as any)._events).join());
  for (let i = 0; i < 20; i += 2) e.emit("n" + i);
  e.on("n4", () => {});
  console.log(e.eventNames().join());
}
{
  // A table that a program put there, with a chain of its own.
  const e = new EventEmitter() as any;
  const chain = { set late(v: unknown) { console.log("setter", typeof v); } };
  e._events = Object.create(chain);
  e._eventsCount = 0;
  e.on("late", () => {});
  e.on("other", () => console.log("other"));
  console.log(Object.keys(e._events).join(), e.emit("other"), e._eventsCount);
}
{
  const e = new EventEmitter() as any;
  Object.defineProperty(e._events, "fixed", { value: () => console.log("fixed"), enumerable: true });
  e.on("free", () => {});
  console.log(e.emit("fixed"), e.eventNames().join());
}
{
  // The wrapper of `once`: its fields, and its removal before the call.
  const e = new EventEmitter();
  const order: string[] = [];
  function given(this: unknown, ...args: unknown[]) {
    order.push(`called ${this === e} ${args.join()} ${e.listenerCount("x")}`);
    e.emit("x", "again");
  }
  e.on("removeListener", (name, fn) => order.push(`removed ${String(name)} ${fn === given}`));
  e.once("x", given);
  const wrapper = e.rawListeners("x")[0] as any;
  console.log(wrapper.name, wrapper.length, wrapper.listener === given, Reflect.ownKeys(wrapper).map(String).join());
  wrapper.extra = 1;
  e.emit("x", 1, 2, 3, 4, 5, 6);
  wrapper("late");
  console.log(order.join(";"), Object.keys(wrapper).join());
}
class Own extends EventEmitter {
  log: string[] = [];
  on(name: string | symbol, fn: (...args: any[]) => void) {
    this.log.push("on " + String(name));
    return super.on(name, fn);
  }
  removeListener(name: string | symbol, fn: (...args: any[]) => void) {
    this.log.push("remove " + String(name));
    return super.removeListener(name, fn);
  }
}
{
  const e = new Own();
  e.once("x", () => e.log.push("call")).on("y", () => {});
  e.emit("x");
  e.off("y", () => {});
  console.log(e.log.join(";"), e.listenerCount("x"));
  const plain = new EventEmitter() as any;
  const calls: string[] = [];
  plain.on = function (name: string, fn: unknown) {
    calls.push(name);
    return EventEmitter.prototype.on.call(this, name, fn as any);
  };
  plain.once("z", () => calls.push("called"));
  plain.emit("z");
  console.log(calls.join());
}
{
  // The count of running walks is a property of the list; it survives a change of kind.
  const e = new EventEmitter() as any;
  const emitting = () => {
    const list = e._events.x;
    const key = Object.getOwnPropertySymbols(list).find((s) => String(s).includes("emitting"));
    return key && list[key];
  };
  e.on("x", (depth: number) => {
    console.log("walks", emitting());
    if (depth < 2) e.emit("x", depth + 1);
  });
  e.on("x", (_: number, fail?: boolean) => {
    if (fail) throw new Error("stop");
  });
  e.emit("x", 0);
  console.log(emitting());
  try { e.emit("x", 2, true); } catch (error) { console.log(String(error), emitting()); }
  e._events.x.note = "mine";
  e.emit("x", 1);
  console.log(emitting(), e._events.x.note);
}
{
  const store = new AsyncLocalStorage<string>();
  const e = new EventEmitter();
  store.run("outer", () => e.once("x", () => console.log(store.getStore())));
  store.run("inner", () => e.emit("x"));
}
