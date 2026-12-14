// Other lazy families touched before the realm global: each is born alone
// and the global adopts its constructor.
const m = new Map<string, number>([["a", 1]]);
const st = new Set([1, 2, 2]);
const e = new Error("boom");
const te = new TypeError("t");
const sym = Symbol("s");
const d = new Date(0);
const p = Promise.resolve(3);
const big = BigInt(7);
const w = new WeakMap();
const re = /q/;
const strUp = "abc".toUpperCase();
console.log(m.get("a"), st.size, e.message, te instanceof Error, String(sym), d.toISOString(), String(big), strUp);
console.log(m.constructor === Map, st.constructor === Set, e.constructor === Error, te.constructor === TypeError);
console.log(Object.getPrototypeOf(TypeError) === Error, Object.getPrototypeOf(TypeError.prototype) === Error.prototype);
console.log(d.constructor === Date, p.constructor === Promise, w.constructor === WeakMap, re.constructor === RegExp);
console.log((globalThis as any).Map === Map, typeof Symbol.for, Object.getOwnPropertyNames(Map).join(","));
p.then((v) => console.log("then", v));
