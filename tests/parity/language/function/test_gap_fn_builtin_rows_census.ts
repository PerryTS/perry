// BLTROWS census: own and `in` presence, and the read, of a fixed key list on
// many built-in function objects (constructors, statics, prototype methods,
// accessors, host functions), cold and through a hot loop.
const g: any = globalThis;
const roots = ["Object", "Function", "Array", "Number", "Boolean", "String", "Date", "Promise", "RegExp",
  "Error", "TypeError", "RangeError", "Map", "Set", "WeakMap", "WeakSet", "Proxy", "ArrayBuffer", "Uint8Array",
  "Int32Array", "Float64Array", "DataView", "BigInt", "WeakRef", "FinalizationRegistry", "parseInt", "parseFloat",
  "isNaN", "encodeURIComponent", "URL", "TextEncoder", "AbortController", "Event", "EventTarget"];
const statics = ["keys", "assign", "isArray", "from", "of", "all", "resolve", "for", "keyFor", "raw", "fromCharCode",
  "now", "parse", "UTC", "isInteger", "revocable", "groupBy", "asUintN", "captureStackTrace"];
const protoMethods = ["push", "map", "slice", "toString", "then", "get", "set", "has", "add", "exec", "test",
  "getTime", "toFixed", "valueOf", "charAt", "deref", "register", "byteLength", "size", "source", "flags"];
const keys = ["length", "name", "prototype", "caller", "arguments", "for", "keyFor", "iterator", "hasInstance",
  "species", "isArray", "from", "of", "all", "resolve", "keys", "assign", "raw", "now", "MAX_SAFE_INTEGER", "EPSILON",
  "isInteger", "stackTraceLimit", "captureStackTrace", "revocable", "groupBy", "BYTES_PER_ELEMENT", "apply", "call",
  "bind", "toString", "constructor", "foo", "hasOwnProperty"];
const list: any[] = [];
const labels: string[] = [];
function add(label: string, f: any): void {
  if (typeof f === "function") { list.push(f); labels.push(label); }
}
for (const r of roots) {
  const c = g[r];
  add(r, c);
  if (typeof c !== "function") continue;
  for (const s of statics) if (Object.prototype.hasOwnProperty.call(c, s)) add(r + "." + s, c[s]);
  const p = c.prototype;
  if (p && typeof p === "object") {
    for (const m of protoMethods) {
      const d = Object.getOwnPropertyDescriptor(p, m);
      if (!d) continue;
      if (typeof d.value === "function") add(r + ".prototype." + m, d.value);
      if (typeof d.get === "function") add("get " + r + "." + m, d.get);
    }
  }
}
add("Math.max", Math.max); add("JSON.parse", JSON.parse); add("Reflect.get", Reflect.get);
add("Atomics.add", (g.Atomics || {}).add); add("console.log", console.log);
add("process.cwd", (g.process || {}).cwd); add("process.nextTick", (g.process || {}).nextTick);
for (let i = 0; i < list.length; i++) {
  const f = list[i];
  const own = keys.map((k) => (Object.prototype.hasOwnProperty.call(f, k) ? 1 : 0)).join("");
  const inn = keys.map((k) => (k in f ? 1 : 0)).join("");
  const rd = ["length", "name", "prototype", "foo", "call"].map((k) => typeof f[k]).join(",");
  console.log(labels[i], own, inn, rd);
}
let o = 0, n = 0, r = 0;
for (let i = 0; i < 40000; i++) {
  const f = list[i % list.length];
  const k = keys[i % keys.length];
  if (f.hasOwnProperty(k)) o++;
  if (k in f) n++;
  if (k !== "caller" && k !== "arguments" && f[k] !== undefined) r++;
}
console.log("hot", list.length, o, n, r);
