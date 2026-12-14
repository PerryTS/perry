// Compiled reads of builtin globals before the program holds the realm
// global (and before any console call) answer the objects the global binds
// later: one identity per family and namespace, and every family works.
const early = {
  Map: Map, Set: Set, Math: Math, JSON: JSON, Reflect: Reflect,
  Uint8Array: Uint8Array, Uint32Array: Uint32Array, Float64Array: Float64Array,
  TextDecoder: TextDecoder, TextEncoder: TextEncoder, ArrayBuffer: ArrayBuffer,
  Array: Array, Function: Function, Date: Date, WeakMap: WeakMap, Promise: Promise,
};
const m = new Map([["a", 1]]);
const s = new Set([1, 2, 2]);
const hi = Math.max(3, 9, 4);
const u8 = new Uint8Array([104, 105]);
const u32 = new Uint32Array(4);
const text = new TextDecoder().decode(u8);
const g = globalThis as any;
for (const name of Object.keys(early)) {
  console.log(name, (early as any)[name] === g[name]);
}
console.log("map", m.get("a"), m instanceof Map, Object.getPrototypeOf(m) === Map.prototype);
console.log("set", s.size, s instanceof g.Set);
console.log("math", hi, Math.floor(2.7), Math.min(5, 1), Object.prototype.toString.call(Math));
console.log("u8", u8.length, u8[1], u8 instanceof Uint8Array, u8.slice(1)[0]);
console.log("u32", u32.length, u32.BYTES_PER_ELEMENT, Uint32Array.BYTES_PER_ELEMENT);
const TA = Object.getPrototypeOf(Uint8Array);
console.log("typedarray", TA === Object.getPrototypeOf(Uint32Array), TA.name, Object.getPrototypeOf(TA.prototype) === Object.prototype);
console.log("toString alias", TA.prototype.toString === Array.prototype.toString, String(u8));
console.log("decoder", text, new TextEncoder().encode("hi").length);
console.log("json", JSON.stringify({ a: [1, 2] }), Reflect.ownKeys({ x: 1 }).join());
console.log("ctor names", Map.name, Set.name, Uint8Array.name, TextDecoder.name);
