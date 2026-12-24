// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17604 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// #17604: an inspect hook or getter inside a container can collect and move
// it. What the formatter prints after that child still comes from the container.
import * as util from "node:util";

function churn(): number {
  const kept: any[] = [];
  for (let i = 0; i < 40; i++) kept.push({ i, s: "k" + i });
  return kept.length;
}
const hook = () => ({ [util.inspect.custom]: () => "hooked " + churn() }) as any;
const show = (label: string, value: any, options: any = {}) =>
  console.log(label, util.inspect(value, options));

function plain() {
  const o: any = { hooked: hook(), after: { a: 1 } };
  o[0] = hook();
  o[1] = { one: "1" };
  o[Symbol("first")] = hook();
  o[Symbol("second")] = { b: "2" };
  o.last = "x".repeat(3);
  show("object", o);
  show("nested", { outer: { inner: hook(), next: ["n"] }, tail: "t" });
}

function arrays() {
  const a: any = [hook(), { a: 1 }, , "s" + 1, [hook(), "in"]];
  a.named = hook();
  a.next = { b: 2 };
  a[Symbol("first")] = hook();
  a[Symbol("second")] = { c: 3 };
  show("array", a);
  show("array field", { a });
  const sparse: any[] = [hook(), "near"];
  sparse[3000000] = { far: "away" };
  show("sparse", sparse);
}

function collections() {
  show("map", new Map<any, any>([[hook(), { v: 1 }], ["k" + 1, hook()], [{ key: 2 }, "v" + 2]]));
  show("set", new Set<any>([hook(), { v: 1 }, "s" + 1]));
  const weakKey = hook();
  show("weakmap", new WeakMap<any, any>([[weakKey, { v: 1 }]]), { showHidden: true });
  show("weakset", new WeakSet<any>([weakKey]), { showHidden: true });
}

class Base {
  get inherited() { churn(); return { from: "base" }; }
  set inherited(_v: any) {}
}
class Point extends Base {
  first: any = hook();
  second: any = { y: 2 };
  third = "t" + 3;
  get own() { churn(); return { from: "point" }; }
  get other() { churn(); return "other" + 1; }
}

function errors() {
  const error: any = new Error("boom");
  error.stack = "";
  error.first = hook();
  error.second = { s: 2 };
  error.third = "t" + 3;
  const text = util.inspect(error);
  console.log("error", ["hooked 40", "s: 2", "'t3'"].map((part) => text.includes(part)));
  const many = util.inspect(new AggregateError([hook(), { e: 1 }, "e" + 2], "many"));
  console.log("aggregate", ["hooked 40", "e: 1", "'e2'"].map((part) => many.includes(part)));
  const caused = util.inspect(new Error("outer", { cause: { inner: hook(), why: "w" + 1 } }));
  console.log("cause", ["hooked 40", "'w1'"].map((part) => caused.includes(part)));
}

function functions() {
  const f: any = function named() {};
  f.first = hook();
  f.second = { s: 2 };
  f.third = [3];
  show("function", f);
  show("proxy", new Proxy({ a: hook() }, { get: undefined }), { showProxy: true });
}

function accessors() {
  const o: any = {
    get first() { churn(); return { g: 1 }; },
    get second() { churn(); return this === o; },
    third: { t: 3 },
  };
  show("getters", o, { getters: true });
  show("hidden", new Point(), { showHidden: true, getters: true });
}

function cycles() {
  const o: any = { hooked: hook() };
  o.self = o;
  o.list = [hook(), o];
  o.list.push(o.list);
  show("circular object", o);
  const m = new Map<any, any>([["hooked", hook()]]);
  m.set("self", m);
  show("circular map", m);
  const s = new Set<any>([hook()]);
  s.add(s);
  show("circular set", s);
  // A nested inspect call keeps its own references.
  const other: any = { name: "other" };
  other.self = other;
  const outer: any = { hooked: { [util.inspect.custom]: () => util.inspect(other) + churn() } };
  outer.self = outer;
  show("nested inspect", outer);
  // One that throws leaves nothing open.
  const bad = { [util.inspect.custom]() { throw new Error("no"); } };
  const survivor: any = {
    hooked: {
      [util.inspect.custom]() {
        try { util.inspect({ list: [bad] }); } catch {}
        return "survived " + churn();
      },
    },
  };
  survivor.self = survivor;
  show("nested throw", survivor);
}

function changes() {
  // The keys are those the object had when its inspection began.
  const o: any = { zero: 0, hooked: null, replaced: { r: 1 }, kept: { k: 2 } };
  o.hooked = {
    [util.inspect.custom]() {
      o.replaced = { r: "new" };
      o.added = { late: 1 };
      return "changed " + churn();
    },
  };
  show("changed", o);
}

function members() {
  const self: any = { x: 1, [util.inspect.custom]: () => self };
  show("hook returns this", { self });
  show("hook past the depth cap", { a: { b: { c: hook() } } });
  show("quoted members", new Map([["it's", "a\nb"]]));
  const f: any = function named() {};
  f.text = "s";
  f.self = f;
  show("function", f);
  show("function past the cap", { a: { b: { c: f } } });
  show("symbol accessor", { get [Symbol("x")]() { return 1; } });
  show("index keys", { named: hook(), 7: "seven", 3: { t: 3 } });
}

function comparisons() {
  const make = () => ({ hooked: hook(), after: { a: 1 }, list: new Set([{ s: "s" + 1 }]) });
  console.log("equal", util.isDeepStrictEqual([make().after, "x" + 1], [make().after, "x" + 1]));
  console.log("format", util.format("%o %s|", [1], "s" + 1, make(), make().after));
}

for (let round = 0; round < 2; round++) {
  plain();
  arrays();
  collections();
  show("class", new Point());
  errors();
  functions();
  accessors();
  cycles();
  changes();
  members();
  comparisons();
}
