// Unusual event names, the receiver and the argument count of a listener, and
// emitters that are not plain `new EventEmitter()` objects.
import { EventEmitter } from "node:events";
import util from "node:util";

const sym = Symbol("event");
const names: any[] = ["__proto__", "constructor", "toString", "hasOwnProperty", "length", "", "0", 1, -1, 1.5, NaN, null, undefined, true, sym, "é", "a rather long event name"];
for (const make of [() => new EventEmitter(), () => new (class extends EventEmitter {})()]) {
  const e = make();
  for (const name of names) {
    const none = e.emit(name, 1);
    let calls = 0;
    const f = function (this: unknown) {
      calls += this === e ? 1 : 100;
    };
    e.on(name, f);
    const one = e.emit(name, 1);
    e.on(name, f);
    const two = e.emit(name, 1);
    console.log(String(name), none, one, two, calls, e.listenerCount(name));
  }
  console.log(e.eventNames().map(String).join("|"));
}

function count(this: any) {
  console.log("args", arguments.length, [...arguments].join(), this?.constructor?.name);
}
{
  const e = new EventEmitter();
  e.on("x", count);
  e.on("x", (...rest: any[]) => console.log("rest", rest.length));
  e.on("x", (a?: any, b = "default") => console.log("fixed", a, b));
  e.emit("x");
  e.emit("x", undefined);
  e.emit("x", 1);
  e.emit("x", 1, 2);
  e.emit("x", 1, 2, 3);
  e.emit("x", 1, 2, 3, 4);
  e.emit("x", 1, 2, 3, 4, 5, 6, 7);
  e.emit("x", ...[1, 2, 3, 4, 5]);
}
{
  const o: any = { own: 1 };
  Object.setPrototypeOf(o, EventEmitter.prototype);
  (EventEmitter as any).call(o);
  o.on("x", count);
  console.log("plain", o.emit("x", 1), Object.keys(o).join());
}
{
  function Old(this: any) {
    (EventEmitter as any).call(this);
    this.name = "old";
  }
  util.inherits(Old as any, EventEmitter);
  const o = new (Old as any)();
  o.on("x", function (this: any) {
    console.log("inherits", this.name, this === o);
  });
  o.on("x", count);
  console.log(o.emit("x", 1, 2), o instanceof EventEmitter);
}
{
  // Never initialized: `on` makes the table.
  const o: any = Object.create(EventEmitter.prototype);
  console.log("bare", o.emit("x"));
  o.on("x", count);
  console.log(o.emit("x", 1), o._eventsCount);
}
{
  class Loud extends EventEmitter {
    log: string[] = [];
    emit(name: any, ...args: any[]): boolean {
      this.log.push("emit " + String(name));
      return super.emit(name, ...args);
    }
    on(name: any, f: any): this {
      this.log.push("on " + String(name));
      return super.on(name, f);
    }
  }
  const e = new Loud();
  e.on("x", count);
  e.addListener("x", count);
  e.once("y", count);
  e.emit("x", 1);
  e.emit("y", 2);
  e.emit("z");
  console.log(e.log.join());
}
{
  const e = new EventEmitter();
  const a = () => console.log("a");
  const b = () => console.log("b");
  e.on("x", a);
  console.log((e as any)._events.x === a, (e as any)._eventsCount);
  (e as any)._events.x = b;
  e.emit("x");
  (e as any)._events = { x: [a, b], y: a };
  (e as any)._eventsCount = 2;
  console.log(e.emit("x"), e.emit("y"), e.emit("z"), e.listenerCount("x"));
  (e as any)._events.x.push(a);
  e.emit("x");
  (e as any)._events.x.length = 1;
  e.emit("x");
  e.off("x", a);
  console.log(e.emit("x"), (e as any)._eventsCount);
  (e as any)._events = undefined;
  console.log(e.emit("y"));
  e.on("y", b);
  console.log(e.emit("y"));
}
{
  // A frozen list, an array-like and an accessor in the table.
  const e = new EventEmitter();
  const a = () => console.log("a");
  let reads = 0;
  (e as any)._events = {
    like: { 0: a, 1: a, length: 2 },
    get read() {
      reads++;
      return a;
    },
  };
  for (const name of ["read"]) console.log(name, e.emit(name), reads);
}
{
  const e = new EventEmitter();
  for (let i = 0; i < 3; i++) e.on("x", () => {});
  console.log(e.getMaxListeners());
  e.setMaxListeners(4);
  process.emitWarning = ((w: any) => console.log(w.name, w.count, w.type)) as any;
  e.on("x", () => {});
  e.on("x", () => {});
  e.on("x", () => {});
  console.log((e as any)._events.x.warned);
  e.emit("x");
}
