// The realm global built after early family and namespace reads keeps its
// declared key order and attributes.
const a = Math.max(1, 2);
const b = new Map();
const c = new Uint8Array(2);
const d = new Set();
const e = TextDecoder;
const g = globalThis as any;
const names = Object.getOwnPropertyNames(globalThis);
// Groups whose relative order node and the declared realm agree on.
for (const watch of [
  ["Object", "Function", "Map", "Set", "TextEncoder", "TextDecoder"],
  ["Object", "Function", "Uint8Array", "Uint32Array", "TextEncoder", "TextDecoder"],
  ["Object", "Function", "Math", "Reflect"],
]) {
  console.log(names.filter((n) => watch.includes(n)).join(","));
}
for (const n of ["Map", "Math", "Uint8Array", "TextDecoder", "Set"]) {
  const desc = Object.getOwnPropertyDescriptor(globalThis, n)!;
  console.log(n, desc.writable, desc.enumerable, desc.configurable, desc.value === g[n]);
}
console.log(a, b.size, c.length, d.size, typeof e);
