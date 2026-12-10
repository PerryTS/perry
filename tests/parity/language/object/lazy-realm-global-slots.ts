// Lazy realm step 4: the global is bound by slot stores. Every declared
// binding reads back with its declared attributes and value, by a static
// name, a computed key and the global's own-key reflection.
const names = [
  "globalThis", "global", "Array", "Object", "Map", "Error", "TypeError", "Date",
  "Uint8Array", "Promise", "Symbol", "eval", "fetch", "structuredClone", "atob",
  "setTimeout", "queueMicrotask", "parseInt", "parseFloat", "isNaN", "encodeURIComponent",
  "Math", "JSON", "Reflect", "Atomics", "Intl", "NaN", "Infinity", "undefined",
];
const g: any = globalThis;
for (const n of names) {
  const d = Object.getOwnPropertyDescriptor(g, n)!;
  const v = g[n];
  console.log(n, typeof v, d.writable, d.enumerable, d.configurable, d.value === v || (v !== v && d.value !== d.value));
}
const own = Object.getOwnPropertyNames(g);
console.log("own", names.every((n) => own.includes(n)));
const keys = Object.keys(g);
console.log("keys", ["global", "setTimeout", "fetch", "performance", "atob"].map((n) => keys.includes(n)).join(","));
console.log("hidden", ["Math", "Array", "parseInt", "NaN"].map((n) => keys.includes(n)).join(","));
console.log("same", g["Ma" + "th"] === Math, g["Arr" + "ay"] === Array, g.parseInt === parseInt, Number.parseInt === parseInt);
console.log("self", g.globalThis === g, g.global === g);
const mf: any = Math.floor;
console.log("floor", typeof mf, mf(2.5), mf.name, mf.length);
console.log("reflect", typeof Reflect.ownKeys, Reflect.ownKeys({ b: 1, a: 2 }).join(","));
console.log("json", JSON.stringify({ a: [1, "x"] }), Object.prototype.toString.call(JSON));
g.parseInt = function () { return 7; };
console.log("rebound", g.parseInt("1"), Object.getOwnPropertyDescriptor(g, "parseInt")!.enumerable);
