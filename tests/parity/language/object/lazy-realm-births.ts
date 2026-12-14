// LAZY2 step 1: every builtin family but Object and Function is born at its
// first observation. Each case observes a family without naming its global
// first, then checks the family is the realm's (identity, keys, order).

const log = (...xs: unknown[]) => console.log(...xs);

// Literals reach their family through a property read.
log("array", [3, 1, 2].map((x) => x * 2).join(","), [].concat([1] as never[]).length);
log("string", "abc".toUpperCase(), "a-b".split("-").length, "x".padStart(3, "."));
log("number", (12.345).toFixed(1), (255).toString(16));
log("boolean", true.toString(), false.valueOf());
const sym = Symbol("s");
log("symbol", sym.toString(), sym.description);
log("bigint", (10n ** 20n).toString(), (5n).toLocaleString());
log("regexp", /a(b)/.exec("xab")?.[1], "a1b2".replace(/\d/g, "#"));

// A TypeError the runtime throws, caught and inspected.
try {
  (null as any).foo;
} catch (e: any) {
  log("thrown", e instanceof TypeError, e instanceof Error, e.constructor === TypeError, e.name);
  log("thrown proto", Object.getPrototypeOf(e) === TypeError.prototype,
    Object.getPrototypeOf(TypeError) === Error, Object.getPrototypeOf(TypeError.prototype) === Error.prototype);
}

// A Promise from an async function.
async function f() { return 1; }
const p = f();
log("promise", p instanceof Promise, Object.getPrototypeOf(p) === Promise.prototype, typeof p.then);

// Map / Set iteration.
const m = new Map([[1, "a"], [2, "b"]]);
const s = new Set([1, 2, 2, 3]);
log("map", [...m.keys()].join(","), [...m.entries()].length, m.size);
log("set", [...s].join(","), [...s.values()].length);
const it = [1, 2][Symbol.iterator]();
log("iterator", typeof it.next, Object.getPrototypeOf(Object.getPrototypeOf(Object.getPrototypeOf(it))) === Object.prototype);

// Object.getPrototypeOf before naming the constructor.
log("gpo", Object.getPrototypeOf([]) === Array.prototype, Object.getPrototypeOf("") === String.prototype);
log("gpo num", Object.getPrototypeOf(1) === Number.prototype, Object.getPrototypeOf(true) === Boolean.prototype);

// instanceof before and after the family's first use.
const before = [] instanceof Array;
const wr = { x: 1 } instanceof Map;
new Map();
log("instanceof", before, wr, new Map() instanceof Map, {} instanceof Set, new Set() instanceof Set);

// The global as a value.
const g: any = globalThis;
const names = Object.getOwnPropertyNames(globalThis);
const core = ["Array", "String", "Number", "Boolean", "Symbol", "BigInt", "RegExp", "Error",
  "TypeError", "RangeError", "Promise", "Map", "Set", "URL", "URLSearchParams", "EventTarget",
  "Iterator", "WebSocket", "Response"];
log("names order", core.filter((n) => names.includes(n)).map((n) => names.indexOf(n)).every((v, i, a) => i === 0 || a[i - 1] < v));
for (const n of core) {
  const d = Object.getOwnPropertyDescriptor(globalThis, n)!;
  log("global", n, typeof g[n], g[n].name, g[n].length, d.writable, d.enumerable, d.configurable,
    typeof g[n].prototype, g[n].prototype?.constructor === g[n]);
}
log("enumerable", Object.keys(globalThis).filter((k) => core.includes(k)).length);
log("statics", Object.getOwnPropertyNames(Number).join(","));
log("statics", ["for", "keyFor", "iterator", "asyncIterator"].every((k) => Object.getOwnPropertyNames(Symbol).includes(k)), typeof Symbol.iterator, Symbol.for("k") === Symbol.for("k"));
log("statics", Object.getOwnPropertyNames(Promise).join(","));
log("statics", Object.getOwnPropertyNames(Array).join(","), Object.getOwnPropertyNames(Error).sort().join(","));

// Subclassing.
class E extends Error { constructor(m: string) { super(m); this.name = "E"; } }
class A extends Array<number> {}
class M extends Map<string, number> { get twice() { return this.size * 2; } }
class P extends Promise<number> {}
const e = new E("boom");
log("sub error", e instanceof E, e instanceof Error, e.message, String(e), Object.getPrototypeOf(E) === Error);
const a = A.from([1, 2, 3]);
log("sub array", a instanceof A, a.length, a.map((x) => x + 1) instanceof A);
const mm = new M([["a", 1]]);
log("sub map", mm instanceof Map, mm.twice, mm.get("a"));
const pp = P.resolve(3);
log("sub promise", pp instanceof P, pp instanceof Promise);
pp.then((v) => log("resolved", v));
