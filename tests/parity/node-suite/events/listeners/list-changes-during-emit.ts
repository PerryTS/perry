// parity-gc: stress
// A list of listeners that changes while `emit` walks it, on every kind of emitter.
import { EventEmitter } from "node:events";
import { Readable, Writable } from "node:stream";

class Sub extends EventEmitter {
  label = "sub";
}
function make(kind: string): any {
  if (kind === "emitter") return new EventEmitter();
  if (kind === "subclass") return new Sub();
  if (kind === "readable") return new Readable({ read() {} });
  if (kind === "writable") return new Writable({ write(_c, _e, done) { done(); } });
  const own: any = new EventEmitter();
  own._events = kind === "own plain map" ? { other() {} } : Object.create({ inherited() {} });
  own._eventsCount = 1;
  return own;
}

for (const kind of ["emitter", "subclass", "readable", "writable", "own plain map", "own chained map"]) {
  for (const event of ["custom", "close", "7"]) {
    const log: string[] = [];
    const e = make(kind);
    const add = (name: string, body = () => {}) => {
      const f = function (this: any, ...args: any[]) {
        log.push(name + ":" + (this === e) + ":" + args.join());
        body();
      };
      Object.defineProperty(f, "name", { value: name });
      return f;
    };
    const late = add("late");
    const c = add("c");
    const b = add("b", () => { e.on(event, late); e.removeListener(event, c); });
    const a = add("a", () => { e.removeListener(event, a); });
    e.on(event, a).on(event, b).on(event, c);
    e.once(event, add("once", () => { e.emit(event, "inner"); }));
    e.prependListener(event, add("first"));
    e.prependOnceListener(event, add("firstOnce"));
    e.emit(event, 1, 2);
    log.push("|" + e.listeners(event).map((f: any) => f.name));
    e.emit(event, 3);
    e.off(event, b);
    log.push("|" + e.rawListeners(event).map((f: any) => f.name));
    e.removeAllListeners(event);
    log.push("|" + e.emit(event) + e.listenerCount(event) + String(e._eventsCount));
    console.log(kind, event, log.join(" "));
  }
}

// A listener that throws leaves the list usable, and later changes edit it in place.
const thrower = new EventEmitter();
const seen: string[] = [];
const bad = () => { throw new Error("stop"); };
const good = () => { seen.push("good"); };
thrower.on("x", bad).on("x", good);
for (let i = 0; i < 2; i++) {
  try { thrower.emit("x"); } catch (error: any) { seen.push(error.message); }
}
const list = (thrower as any)._events.x;
thrower.on("x", () => { seen.push("third"); });
console.log(list === (thrower as any)._events.x, list.length);
thrower.off("x", bad);
thrower.emit("x");
console.log(seen.join(), typeof (thrower as any)._events.x);

// A list with its own method, and an accessor element.
for (const change of ["own push", "own pop", "accessor"]) {
  const e: any = new EventEmitter();
  const out: string[] = [];
  const one = () => { out.push("one"); };
  const two = () => { out.push("two"); };
  e.on("x", one).on("x", two);
  const l = e._events.x;
  if (change === "own push") l.push = function (f: any) { out.push("push"); return Array.prototype.push.call(this, f); };
  if (change === "own pop") l.pop = function () { out.push("pop"); return Array.prototype.pop.call(this); };
  if (change === "accessor") Object.defineProperty(l, 0, { get() { out.push("get"); return one; }, set() {}, configurable: true });
  for (const step of [() => e.emit("x"), () => e.on("x", one), () => e.off("x", two), () => e.emit("x")]) {
    try { step(); } catch (error: any) { out.push(error.constructor.name); }
  }
  console.log(change, out.join());
}

// Several events come and go: the names keep node's order.
const many = new EventEmitter();
const f = () => {};
for (const n of ["a", "b", "c"]) many.on(n, f);
many.off("b", f).on("b", f).off("a", f).on("d", f);
console.log(many.eventNames(), Reflect.ownKeys((many as any)._events), (many as any)._eventsCount);

// Rejections are captured from a list too.
const cap = new EventEmitter({ captureRejections: true });
cap.on("error", (error) => console.log("captured", error.message));
cap.on("job", async () => { throw new Error("async"); });
cap.on("job", async () => {});
cap.emit("job");

// Limits count the list's length once.
setImmediate(() => {
  const small = new EventEmitter();
  small.setMaxListeners(2);
  process.on("warning", (w: any) => console.log(w.name, w.count, w.type));
  for (let i = 0; i < 4; i++) small.on("w", () => {});
  console.log(small.listenerCount("w"));
});
