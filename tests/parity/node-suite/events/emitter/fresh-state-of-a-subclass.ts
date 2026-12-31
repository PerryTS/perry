import { EventEmitter } from "node:events";
import { inherits } from "node:util";

const EE: any = EventEmitter;
const keys = (o: any) => Reflect.ownKeys(o).map(String).join(",");
const show = (label: string, o: any) =>
  console.log(label, keys(o), "|", Object.keys(o).join(","), "|", o._eventsCount, o._maxListeners, o.getMaxListeners?.());

class One extends EventEmitter {
  n = 1;
  #hidden = 2;
  constructor(options?: any) {
    super(options);
    (this as any).after = this.#hidden;
  }
}
class Two extends One {
  m = 3;
}
show("plain", new EventEmitter());
show("one", new One());
show("two", new Two());
show("two options", new Two({ captureRejections: true }));
show("two false option", new Two({ captureRejections: false }));

// The symbols are own data properties with the default attributes.
for (const e of [new EventEmitter(), new Two()] as any[]) {
  for (const s of Object.getOwnPropertySymbols(e)) {
    console.log(String(s), JSON.stringify(Object.getOwnPropertyDescriptor(e, s)));
  }
}

// Every instance has its own table.
const a: any = new Two();
const b: any = new Two();
a.on("x", (v: number) => console.log("a", v));
a.once("x", (v: number) => console.log("a once", v));
b.on("y", () => console.log("b"));
console.log(a._events !== b._events, a.emit("x", 1), a.emit("x", 2), b.emit("x"), a._eventsCount, b._eventsCount);
a.removeAllListeners();
show("removed", a);

// State on a prototype between the instance and EventEmitter.prototype.
class Limited extends EventEmitter {}
(Limited.prototype as any)._maxListeners = 3;
show("prototype limit", new Limited());
class Shared extends EventEmitter {}
(Shared.prototype as any)._events = { x: () => console.log("inherited") };
const shared: any = new Shared();
show("prototype events", shared);
console.log(shared.emit("x"));
class Counted extends EventEmitter {
  static stores = 0;
  get _eventsCount(): any { return 7; }
  set _eventsCount(_v: any) { Counted.stores++; }
}
show("prototype accessor", new Counted());
console.log(Counted.stores);
class ReadOnly extends EventEmitter {}
Object.defineProperty(ReadOnly.prototype, "_events", { value: undefined, writable: false });
try {
  show("read-only", new ReadOnly());
} catch (e: any) {
  console.log("read-only", e.name);
}
class Unrelated extends EventEmitter {
  get size() { return 5; }
  static make() { return new this(); }
}
Object.defineProperty(Unrelated.prototype, "fixed", { value: 1 });
show("other accessor", Unrelated.make());

// `init` on receivers that are not fresh.
function Old(this: any) { this.first = 1; EE.call(this); this.last = 2; }
inherits(Old, EventEmitter);
show("inherits", new (Old as any)());
const again: any = new Two();
again.on("x", () => {});
EE.call(again);
show("init again", again);
const bare: any = {};
EE.call(bare);
show("bare", bare);
const own: any = Object.create(EventEmitter.prototype);
own._events = { z: () => console.log("kept") };
EE.call(own);
show("own events", own);
console.log(own.emit("z"));
for (const lock of [Object.freeze, Object.seal, Object.preventExtensions] as any[]) {
  try {
    const locked = lock(Object.create(EventEmitter.prototype));
    EE.call(locked);
    show("locked", locked);
  } catch (e: any) {
    console.log("locked", e.name);
  }
}

// `init` on what is no emitter: the error of its first read, and the traps of
// a Proxy, whose prototype is not asked for.
for (const [label, f] of [
  ["undefined", () => EE.init.call(undefined)],
  ["null", () => EE.init.call(null)],
  ["no receiver", () => (0, EE.init)()],
] as [string, () => void][]) {
  try { f(); console.log(label, "no error"); } catch (e: any) { console.log(label, e.name, e.message); }
}
for (const target of [{}, Object.create(EventEmitter.prototype)]) {
  const traps: string[] = [];
  const handler: any = {
    get(t: any, k: any, r: any) { traps.push("get " + String(k)); return Reflect.get(t, k, r); },
    set(t: any, k: any, v: any, r: any) { traps.push("set " + String(k)); return Reflect.set(t, k, v, r); },
    getPrototypeOf(t: any) { traps.push("getPrototypeOf"); return Reflect.getPrototypeOf(t); },
  };
  EE.init.call(new Proxy(target, handler));
  console.log(traps.slice(0, traps.indexOf("set _eventsCount") + 1).join(), target._eventsCount);
}

// The live default of captureRejections.
EE.captureRejections = true;
const captures = (o: any) => o[Object.getOwnPropertySymbols(o).find((s) => s.description === "kCapture")!];
console.log(captures(new EventEmitter()), captures(new Two()), captures(new Two({ captureRejections: false })));
EE.captureRejections = false;
console.log(captures(new EventEmitter()), captures(new Two()));
const reads: string[] = [];
new Two({ get captureRejections() { reads.push("read"); return true; } });
console.log(reads.join(","));
try {
  new Two({ captureRejections: 1 });
} catch (e: any) {
  console.log(e.code);
}

// A replaced initializer, or a replaced `call` of it, runs.
const init = EE.init;
init.call = function (self: any, options: any) {
  console.log("own call", keys(self), options);
  return Function.prototype.call.apply(init, [self, options]);
};
show("own call", new Two());
delete init.call;
EE.init = function (this: any, options: any) {
  console.log("replaced", keys(this), options === undefined);
  init.call(this, options);
  this.mark = 1;
};
show("replaced plain", new EventEmitter());
show("replaced two", new Two());
EE.init = init;
show("restored", new Two());
