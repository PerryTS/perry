// @ts-nocheck
// globalThis.Object replaced by a Proxy of itself: `.prototype` runs its get trap.
const O = Object;
let n = 0;
globalThis.Object = new Proxy(O, { get(t, k, r) { n++; return Reflect.get(t, k, r); } });
const o = { a: 1 };
let s = 0;
for (let i = 0; i < 4; i++) { if (Object.prototype.hasOwnProperty.call(o, "a")) s++; }
console.log(s, n);
