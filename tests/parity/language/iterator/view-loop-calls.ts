// A loop over source.values(), .keys() or .entries() calls that method as any
// other call does, and iterates what it returned: an iterator that the program
// also holds goes on from where the loop left it.
import * as shelf from "./fixtures/view_loop_shelf.ts";
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));

const values = (source: any) => {
  const seen: any[] = [];
  for (const v of source.values()) seen.push(v);
  return seen;
};
const keys = (source: any) => {
  const seen: any[] = [];
  for (const k of source.keys()) seen.push(k);
  return seen;
};
const pairs = (source: any) => {
  const seen: any[] = [];
  for (const [k, v] of source.entries()) seen.push(k, v);
  return seen;
};
const all = (name: string, source: any) => log(name, values(source), keys(source), pairs(source));

// Receivers whose methods are the program's.
class Bag {
  items = [3, 4];
  values() { return this.items; }
  keys() { return new Set(this.items); }
  entries() { return new Map(this.items.map((item, i) => [i, item])); }
}
class Late extends Bag {
  *values(): any { yield* super.values(); yield "late"; }
  entries(): any { return super.entries().entries(); }
}
class Fixed {
  static values() { return ["static"]; }
  static keys() { return "ab"; }
  static entries() { return [["k", "v"]].values(); }
}
const read: string[] = [];
const getters: any = {};
for (const name of ["values", "keys", "entries"]) {
  Object.defineProperty(getters, name, { get() { read.push(name); return () => [[name, this === getters]]; } });
}
const proxied: any = new Proxy(new Bag(), { get(target: any, key) { read.push(String(key)); return target[key]; } });
all("instance", new Bag());
all("subclass", new Late());
all("static", Fixed);
all("namespace", shelf);
all("getter", getters);
all("proxy", proxied);
log("read", read);

class Tags extends Map<string, number> {}
class Loud extends Set<string> {
  values(): any { return [...super.values()].map((v) => v.toUpperCase()); }
}
all("map subclass", new Tags([["a", 1]]));
all("set subclass", new Loud(["a", "b"]));
all("own", Object.assign(new Map([["a", 1]]), { values: () => ["own"], keys: () => ["own"] }));
all("typed array", new Uint8Array([5, 6]));

for (const bad of [null, undefined, 7, {}, { values: 1, keys: 1, entries: 1 }, { values: () => 1, keys: () => ({}), entries: () => null }] as any[]) {
  const names: string[] = [];
  for (const loop of [values, keys, pairs]) {
    try { loop(bad); names.push("no error"); } catch (error: any) { names.push(error.constructor.name); }
  }
  log("bad", names);
}

// The iterator that the call returned is the program's too.
const makers: Record<string, () => any> = {
  array: () => ["a0", "a1", "a2", "a3", "a4"],
  map: () => new Map(["m0", "m1", "m2", "m3", "m4"].map((v, i) => [i, v])),
  set: () => new Set(["s0", "s1", "s2", "s3", "s4"]),
};
for (const name of Object.keys(makers)) {
  for (const view of ["values", "keys", "entries"]) {
    const it = makers[name]()[view]();
    const held: any = { values: () => it, keys: () => it, entries: () => it };
    const seen: any[] = [];
    if (view === "values") for (const v of held.values()) { seen.push(v); if (seen.length === 1) seen.push(it.next().value); else break; }
    if (view === "keys") for (const k of held.keys()) { seen.push(k); if (seen.length === 1) seen.push(it.next().value); else break; }
    if (view === "entries") for (const [k, v] of held.entries()) { seen.push(k, v); if (seen.length === 2) seen.push(it.next().value); else break; }
    log(`${name}.${view} shared`, seen, it.next(), values(held), it.next(), values(held));
  }
}

// The kind that the iterator has, not the one that the method's name says.
const crossed: any = {
  values: () => new Map([["k", "v"]]).entries(),
  keys: () => new Map([["k", "v"]]).values(),
  entries: () => new Map([["key", "value"]]).keys(),
};
all("crossed", crossed);

// The iterator takes members while the loop runs.
for (const name of Object.keys(makers)) {
  const it = makers[name]().values();
  let closed = 0;
  let step = 0;
  const seen: any[] = [];
  for (const v of { values: () => it }.values()) {
    seen.push(v);
    if (step++ === 0) {
      for (let i = 0; i < 40; i++) it[`extra${i}`] = i;
      // The loop took `next` when it started.
      it.next = () => ({ done: true, value: undefined });
      it.return = () => { closed++; return {}; };
    }
    if (step === 3) break;
  }
  log(`${name} members`, seen, closed, it.extra39);
}

// What it iterates changes between two steps.
const grown: any = ["g0", "g1"];
const steps: any[] = [];
for (const [i, v] of grown.entries()) {
  steps.push([i, v]);
  if (i < 60) grown.push(`g${grown.length}`);
  if (i === 61) grown.length = 10;
}
log("grown", steps.length, steps.slice(-2), grown.length);
for (const make of [() => new Map<any, any>(), () => new Set<any>()]) {
  const source: any = make();
  const add = (n: number) => (source.set ? source.set(n, n) : source.add(n));
  for (let n = 0; n < 100; n++) add(n);
  const seen: any[] = [];
  for (const k of source.keys()) {
    seen.push(k);
    if (k === 50) for (let n = 0; n < 90; n++) if (n !== 60) source.delete(n);
    if (k === 95) add(200);
  }
  log("shrunk", seen.length, seen.slice(-13));
}

// An iterator with a prototype of the program's.
const base = new Map([[1, 2]]).values();
const proto = Object.create(Object.getPrototypeOf(base));
proto.next = function (this: any) { const step = base.next(); return { done: step.done, value: "mine" }; };
const other: any = Object.setPrototypeOf(new Map([[1, 2], [3, 4]]).values(), proto);
log("prototype", values({ values: () => other }));
