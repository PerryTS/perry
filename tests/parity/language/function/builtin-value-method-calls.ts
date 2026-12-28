// A method call on a built-in value of unproven type is a Get and a Call: an own
// property first, then the prototype chain, with the value as the receiver. The
// calls run before and after the program reads the built-in prototypes.
const pick = (x: any): any => x;
const text = (v: any): string => {
  if (typeof v === "bigint") return `${v}n`;
  if (typeof v === "symbol") return v.toString();
  if (v !== null && typeof v === "object" && typeof v.next === "function") return JSON.stringify([...v]);
  return typeof v === "object" ? JSON.stringify(v) : String(v);
};
const show = (label: string, run: () => any) => {
  try { console.log(label, text(run())); } catch (e: any) { console.log(label, e.constructor.name); }
};
class SubMap extends Map<any, any> { twice() { return this.size * 2; } }
class LoudMap extends Map<any, any> { get(k: any) { return ["loud", super.get(k)]; } }
class SubSet extends Set<any> {}
class SubDate extends Date {}
class SubPromise extends Promise<any> {}

const map = () => pick(new Map<any, any>([[1, "a"], [2, "b"]]));
const set = () => pick(new Set<any>([1, 2]));

function calls() {
  // Each kind, with the arguments it takes, too few and too many.
  show("map.forEach", () => { const r: any[] = []; const m = map(); m.forEach(function (this: any, v: any, k: any, self: any) { r.push(v, k, self === m, this === undefined); }); return r; });
  show("map.forEach thisArg", () => { const r: any[] = []; map().forEach(function (this: any, v: any) { r.push(v + this.t); }, { t: "t" }, "extra"); return r; });
  show("map.forEach()", () => map().forEach());
  show("map.get()", () => map().get());
  show("map.get(1, 2, 3)", () => map().get(1, 2, 3));
  show("map.set returns", () => { const m = map(); return m.set(3) === m && m.has(3) && m.get(3) === undefined; });
  show("map.keys(0)", () => map().keys(0));
  show("map.entries", () => map().entries());
  show("map.values", () => map().values());
  show("map.clear", () => { const m = map(); return [m.clear(1), m.size]; });
  show("map.delete()", () => map().delete());
  show("map.size()", () => map().size());
  show("map.nope()", () => map().nope());
  show("map.valueOf", () => { const m = map(); return m.valueOf() === m; });
  show("map.toString", () => map().toString());
  show("set.forEach", () => { const r: any[] = []; set().forEach((a: any, b: any) => r.push(a, b)); return r; });
  show("set.add chain", () => { const s = set(); return s.add(3) === s && s.add() === s && s.size; });
  show("set.union", () => [...set().union(new Set([9]))]);
  show("set.keys", () => set().keys());
  show("string.slice", () => pick("abcdef").slice());
  show("string.slice 4 args", () => pick("abcdef").slice(1, 3, 5, 7));
  show("string.padEnd", () => pick("ab").padEnd(5, "-", 0));
  show("string.concat", () => pick("ab").concat(1, 2, 3, 4));
  show("string.toString", () => pick("ab").toString());
  show("string.length()", () => pick("ab").length());
  show("string.0()", () => pick("ab")["0"]());
  show("number.toFixed", () => pick(1.005).toFixed());
  show("number.toString 2", () => pick(255).toString(16, 1));
  show("number.valueOf", () => pick(-0).valueOf());
  show("boolean.toString", () => pick(true).toString());
  show("bigint.toString", () => pick(255n).toString(16));
  show("symbol.toString", () => pick(Symbol("s")).toString());
  show("date.getTime", () => pick(new Date(5)).getTime(1));
  show("date.setTime", () => { const d = pick(new Date(5)); return [Number.isNaN(d.setTime()), Number.isNaN(d.getTime())]; });
  show("date.toISOString", () => pick(new Date(0)).toISOString());
  show("regexp.exec", () => pick(/b/).exec("abc").index);
  show("regexp.test()", () => pick(/undefined/).test());
  show("error.toString", () => pick(new RangeError("r")).toString());
  show("float64.map", () => [...pick(new Float64Array([1, 2])).map((v: number) => v * 2)]);
  show("float64.fill", () => [...pick(new Float64Array(2)).fill(7)]);
  show("uint8.indexOf", () => pick(new Uint8Array([4, 5])).indexOf(5));
  show("uint8.subarray", () => pick(new Uint8Array([4, 5])).subarray(1).length);
  show("buffer.toString", () => pick(Buffer.from("hey")).toString("latin1"));
  show("array.forEach thisArg", () => { const r: any[] = []; pick([1, 2]).forEach(function (this: any, v: any) { r.push(v + this.n); }, { n: 1 }); return r; });
  show("array.concat", () => pick([1]).concat([2], 3));

  // An own property, an own getter, and a prototype of its own.
  for (const [kind, make] of [["map", map], ["set", set], ["date", () => pick(new Date(5))], ["promise", () => pick(Promise.resolve(1))], ["float64", () => pick(new Float64Array(1))]] as [string, () => any][]) {
    show(`${kind} own method`, () => { const r = make(); r.toString = function (this: any, n: any) { return this === r ? n : "?"; }; return r.toString("own"); });
    show(`${kind} own getter`, () => {
      const r = make(); let reads = 0;
      Object.defineProperty(r, "valueOf", { get() { reads++; return () => reads; }, configurable: true });
      return [r.valueOf(), r.valueOf(), reads];
    });
    show(`${kind} unrelated own`, () => { const r = make(); r.note = 1; return r.valueOf() === r; });
    show(`${kind} not callable`, () => { const r = make(); r.valueOf = 1; return r.valueOf(); });
    show(`${kind} deleted own`, () => { const r = make(); r.valueOf = 1; delete r.valueOf; return r.valueOf() === r; });
    show(`${kind} relinked`, () => { const r = make(); Object.setPrototypeOf(r, { valueOf() { return "relinked"; } }); return r.valueOf(); });
    show(`${kind} null prototype`, () => { const r = make(); Object.setPrototypeOf(r, null); return r.valueOf(); });
  }
  show("map relinked keeps no method", () => { const m = map(); Object.setPrototypeOf(m, {}); return m.get(1); });

  // Subclasses, and builtins borrowed by the wrong receiver.
  show("sub map", () => { const m = pick(new SubMap([[1, 2]])); const r: any[] = []; m.forEach((v: any, k: any, self: any) => r.push(v, k, self === m)); return [r, m.get(1), m.twice(), m.set(2, 3) === m, [...m.keys()]]; });
  show("loud map", () => pick(new LoudMap([[1, 2]])).get(1));
  show("sub set", () => { const s = pick(new SubSet([1])); return [s.add(2) === s, [...s.values()]]; });
  show("sub date", () => pick(new SubDate(5)).getTime());
  show("sub promise", () => pick(SubPromise.resolve(1)).then(() => 0) instanceof SubPromise);
  const borrowed = pick({ get: Map.prototype.get, add: Set.prototype.add, getTime: Date.prototype.getTime });
  show("borrowed get", () => borrowed.get(1));
  show("borrowed add", () => borrowed.add(1));
  show("borrowed getTime", () => borrowed.getTime());

  // The method is read before the arguments run.
  show("read first", () => {
    const m = map(); const log: string[] = [];
    Object.defineProperty(m, "get", { get() { log.push("read"); return () => log.push("call"); } });
    m.get((log.push("argument"), 1));
    return log;
  });
}
calls();
const prototypes = [Map, Set, String, Number, Boolean, BigInt, Date, Promise, Array, Float64Array].map((c) => pick(c).prototype);
console.log(prototypes.length);
calls();

// What the program adds to a prototype.
pick(String.prototype).shout = function (this: any) { return `${this}!`; };
pick(Number.prototype).strictly = function (this: any) { "use strict"; return typeof this; };
pick(Map.prototype).both = function (this: any, ...rest: any[]) { return this.size + rest.length; };
show("string added", () => pick("a").shout());
show("number added", () => pick(1).strictly());
show("map added", () => [map().both(1, 2, 3), pick(new SubMap()).both()]);
delete pick(Map.prototype).both;
show("map after delete", () => map().both());

// A builtin that is its own callback runs out of the stack as a RangeError.
const own = pick(new Map());
own.set(own, own.forEach);
show("own callback", () => own.forEach(own.forEach, own));
const again = pick(new Set());
again.add(again.forEach);
show("own set callback", () => again.forEach(again.forEach, again));

// The inherited iterator is the built-in function, whatever a class names `entries` or `values`.
const over = () => ["override"][Symbol.iterator]();
class Tagged extends Map<any, any> { entries(): any { return over(); } values(): any { return over(); } }
class Marked extends Set<any> { entries(): any { return over(); } values(): any { return over(); } }
class Walker extends Map<any, any> { *[Symbol.iterator](): any { yield "own"; yield* super[Symbol.iterator](); } entries(): any { return over(); } }
class Deep extends Tagged { *base() { yield* super[Symbol.iterator](); } }
for (const [name, c] of [["map", new Tagged([[1, 2]])], ["set", new Marked([1])], ["walker", new Walker([[1, 2]])], ["deep", new Deep([[1, 2]])]] as [string, any][]) {
  show(`${name} subclass iterator`, () => {
    const it = c[Symbol.iterator];
    const seen: any[] = [];
    for (const x of c) seen.push(x);
    return [[...it.call(c)], [...c], [...c[Symbol.iterator]()], seen, Array.from(c), [...c.entries()], [...c.values()], typeof it, it.name];
  });
}
class TaggedMap extends Map<any, any> { entries(): any { return over(); } }
class TaggedSet extends Set<any> { values(): any { return over(); } }
const ownMap = pick(new Map([[1, 2]]));
ownMap.entries = over;
const ownSet = pick(new Set([1]));
ownSet.values = over;
for (const [name, c] of [["map one override", new TaggedMap([[1, 2]])], ["set one override", new TaggedSet([1])], ["map own entries", ownMap], ["set own values", ownSet]] as [string, any][]) {
  show(name, () => { const it = c[Symbol.iterator]; return [[...it.call(c)], [...c], [...c[Symbol.iterator]()], Array.from(c), [...c.entries()], [...c.values()]]; });
}
show("super iterator", () => [...pick(new Deep([[3, 4]])).base()]);
show("same iterator", () => [pick(new Tagged())[Symbol.iterator] === Map.prototype.entries, pick(new Marked())[Symbol.iterator] === Set.prototype.values]);
show("unbound iterator", () => { const it = pick(new Tagged())[Symbol.iterator]; return it(); });
show("no string name", () => pick(new Map())["@@iterator"]());

// Collections while the calls run.
let kept = 0;
for (let i = 0; i < 20000; i++) {
  const m = pick(new Map([[i, { v: i }]]));
  m.forEach((v: any) => { kept += { ...v }.v; });
  if (m.get(i, 0).v !== i || [...m.keys()][0] !== i || pick(`k${i}`).padEnd(9, "x", 0).length !== 9) throw new Error("lost");
}
console.log(kept);
