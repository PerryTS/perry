// Node's timer, microtask, clone, base64 and fetch globals are ordinary
// functions: each has its own `prototype` object. The ECMA-262 global
// functions (parseInt, isNaN, encodeURI, eval, ...) are built-in
// non-constructors and have none.
const g: any = globalThis;
const host = ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "setImmediate", "clearImmediate",
  "queueMicrotask", "structuredClone", "atob", "btoa", "fetch"];
const ecma = ["parseInt", "parseFloat", "isNaN", "isFinite", "encodeURI", "decodeURI", "encodeURIComponent",
  "decodeURIComponent", "escape", "unescape", "eval"];
for (const name of host.concat(ecma)) {
  const f = g[name];
  const p = f.prototype;
  const d = Object.getOwnPropertyDescriptor(f, "prototype");
  console.log(
    name,
    "prototype" in f,
    Object.hasOwn(f, "prototype"),
    Object.prototype.hasOwnProperty.call(f, "prototype"),
    f.hasOwnProperty("prototype"),
    typeof p,
    d ? [d.writable, d.enumerable, d.configurable].join("/") : "none",
    p ? p.constructor === f && Object.getPrototypeOf(p) === Object.prototype : "-",
    Object.getOwnPropertyNames(f).sort().join(","),
  );
}
for (const name of ecma) {
  try {
    new g[name]("1");
    console.log("new", name, "constructed");
  } catch (e) {
    console.log("new", name, e instanceof TypeError ? "TypeError" : "other");
  }
}
// Through a hot site that sees both kinds.
let own = 0;
for (let i = 0; i < 1000; i++) {
  const f = g[host[i % host.length]];
  const h = g[ecma[i % ecma.length]];
  if (Object.hasOwn(f, "prototype")) own++;
  if (Object.hasOwn(h, "prototype")) own += 1000;
}
console.log("hot", own);
// Direct references, not through globalThis.
console.log("direct", "prototype" in setTimeout, Object.hasOwn(queueMicrotask, "prototype"),
  typeof structuredClone.prototype, "prototype" in parseInt, typeof (isNaN as any).prototype);
