import { EventEmitter } from "node:events";

// What a program does to `_events` and `_eventsCount` of a subclass's
// instance decides what `emit`, `on`, `off` and `listenerCount` see next.
class One extends EventEmitter {
  n = 1;
}
class Two extends One {
  m = { t: "m" };
  constructor() {
    super();
    (this as any).late = 1;
  }
}
class Wide extends EventEmitter {
  a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; i = 9; j = 10;
}

const attempt = (f: () => any) => {
  try { return f(); } catch (e: any) { return `${e.name}:${e.code ?? ""}`; }
};
const other = () => {};
function use(label: string, e: any) {
  const seen: string[] = [];
  const listen = (v: any) => { seen.push("l" + v); };
  const steps = [
    attempt(() => e.emit("x", 0)),
    attempt(() => e.on("x", listen) === e),
    attempt(() => e.emit("x", 1)),
    attempt(() => e.listenerCount("x")),
    attempt(() => e.once("y", listen) === e),
    attempt(() => e.on("x", other) === e),
    attempt(() => e.emit("y", 2)),
    attempt(() => e.off("x", listen) === e),
    attempt(() => e.off("x", other) === e),
    attempt(() => e.emit("x", 3)),
    attempt(() => e._eventsCount),
    attempt(() => Object.keys(e._events ?? {}).join("+")),
    attempt(() => e.eventNames().map(String).join("+")),
  ];
  console.log(label, steps.join(" "), seen.join("+"), Reflect.ownKeys(e).map(String).join(","));
}

const hear = (tag: string) => () => { console.log("heard", tag); };
const changes: Record<string, (e: any) => any> = {
  nothing: () => {},
  "field added": (e) => { e.extra = 1; e[7] = 2; e[Symbol.for("s")] = 3; },
  "field deleted": (e) => { delete e.n; delete e.a; },
  "field added and deleted": (e) => { e.extra = 1; delete e.extra; },
  "events replaced": (e) => { e._events = { x: hear("replaced") }; },
  "events replaced, no prototype": (e) => { e._events = Object.assign(Object.create(null), { x: hear("null") }); },
  "events shared": (e) => { const o: any = new One(); o.on("x", hear("shared")); e._events = o._events; },
  "events a class instance": (e) => { e._events = new (class { x = hear("class"); })(); },
  "events undefined": (e) => { e._events = undefined; },
  "events deleted": (e) => { delete e._events; },
  "events deleted and set": (e) => { delete e._events; e._events = { x: hear("again") }; },
  "both deleted": (e) => { delete e._events; delete e._eventsCount; },
  "count deleted": (e) => { delete e._eventsCount; },
  "count a string": (e) => { e._eventsCount = "2"; },
  "count NaN": (e) => { e._eventsCount = NaN; },
  "count a fraction": (e) => { e._eventsCount = 0.5; },
  "count high": (e) => { e._eventsCount = 40; },
  "events an accessor": (e) => {
    let v = e._events;
    let gets = 0;
    Object.defineProperty(e, "_events", { get() { gets++; return v; }, set(w) { v = w; }, configurable: true, enumerable: true });
    return () => gets > 0;
  },
  "count an accessor": (e) => {
    let v = 0;
    Object.defineProperty(e, "_eventsCount", { get() { return v; }, set(w) { v = w * 2; }, configurable: true });
  },
  "events read-only": (e) => { Object.defineProperty(e, "_events", { writable: false }); },
  "count read-only": (e) => { Object.defineProperty(e, "_eventsCount", { writable: false }); },
  "events hidden": (e) => { Object.defineProperty(e, "_events", { enumerable: false }); },
  "events defined again": (e) => { Object.defineProperty(e, "_events", { value: { x: hear("defined") } }); },
  "prototype changed": (e) => { Object.setPrototypeOf(e, class extends EventEmitter { k() {} }.prototype); },
  "prototype changed and back": (e) => { const p = Object.getPrototypeOf(e); Object.setPrototypeOf(e, EventEmitter.prototype); Object.setPrototypeOf(e, p); },
  "prototype changed, events deleted": (e) => {
    Object.setPrototypeOf(e, Object.create(EventEmitter.prototype, { _events: { value: { x: hear("inherited") }, writable: true } }));
    delete e._events;
  },
  frozen: (e) => { Object.freeze(e); },
  "frozen with a listener": (e) => { e.on("x", hear("frozen")); Object.freeze(e); },
  sealed: (e) => { Object.seal(e); },
  "not extensible": (e) => { Object.preventExtensions(e); },
  "events frozen": (e) => { e.on("x", hear("frozen map")); Object.freeze(e._events); },
  "newListener heard": (e) => { e.on("newListener", (t: any) => { if (t === "x") e.tag = (e.tag ?? 0) + 1; }); },
  "own emit": (e) => { const emit = e.emit; e.emit = function (...a: any[]) { return emit.apply(this, a); }; },
  "domain of its own": (e) => { e.domain = null; },
};
for (const [label, change] of Object.entries(changes)) {
  for (const C of [One, Two, Wide]) {
    const e = new C();
    const after = change(e);
    use(`${C.name}, ${label}:`, e);
    if (after) console.log(after());
  }
}

// Receivers that only inherit the state, or pass it through.
for (const C of [One, Two, Wide]) {
  const parent: any = new C();
  parent.on("x", hear("parent"));
  const child = Object.create(parent);
  use(`${C.name}, child:`, child);
  console.log(parent._eventsCount, parent.listenerCount("x"));
  const target: any = new C();
  use(`${C.name}, proxy:`, new Proxy(target, {}));
  console.log(target._eventsCount);
  const traps = new Set<string>();
  const watched: any = new Proxy(new C(), {
    get(t, k, r) { traps.add("get " + String(k)); return Reflect.get(t, k, r); },
    set(t, k, v, r) { traps.add("set " + String(k)); return Reflect.set(t, k, v, r); },
  });
  watched.on("x", other);
  watched.emit("x");
  console.log([...traps].join());
}

// Listeners that change the emitter while it emits.
for (const C of [One, Two, Wide]) {
  const e: any = new C();
  const order: string[] = [];
  const last = () => { order.push("last"); };
  e.on("x", () => { order.push("first"); e.off("x", last); e.on("x", () => { order.push("added"); }); });
  e.on("x", last);
  e.emit("x"); e.emit("x");
  e.removeAllListeners();
  e.on("x", () => { order.push("reset"); e._events = Object.create(null); e._eventsCount = 0; });
  e.on("x", last);
  console.log(e.emit("x"), e.emit("x"), order.join());
  e.on("x", () => { order.push("frozen"); Object.freeze(e); });
  e.emit("x");
  console.log(attempt(() => e.on("z", last)), e.listenerCount("x"), e.listenerCount("z"), order.join());
}

// Listeners that allocate: the emitter moves between the read of its state
// and the next one.
const kept: any[] = [];
for (let i = 0; i < 300; i++) {
  for (const C of [One, Two, Wide]) {
    const e: any = new C();
    let sum = 0;
    const l = (v: number) => {
      const junk = [];
      for (let j = 0; j < 40; j++) junk.push({ j, s: "s" + j });
      sum += v + junk.length;
    };
    e.on("a" + (i % 7), l); e.once("b", l); e.on("b", l);
    e.emit("a" + (i % 7), 1); e.emit("b", 1); e.emit("b", 1);
    e.off("b", l);
    if (sum !== 4 * 41 || e._eventsCount !== 1 || e.eventNames().length !== 1) console.log("wrong", C.name, i, sum, e._eventsCount);
    if (i % 25 === 0) kept.push(e);
  }
}
console.log(kept.length, kept.every((e) => e._eventsCount === 1 && e.eventNames().length === 1 && (e.m === undefined || e.m.t === "m")));

// Rejections go to 'error' when asked for.
class Capturing extends EventEmitter {
  n = 1;
  constructor() { super({ captureRejections: true }); }
}
const c: any = new Capturing();
c.on("error", (err: Error) => { console.log("captured", err.message, c._eventsCount); });
c.on("x", async () => { throw new Error("late"); });
c.emit("x");
