// @ts-nocheck
// hasOwnProperty read through a Proxy of Object.prototype.
let n = 0;
const P = new Proxy(Object.prototype, { get(t, k, r) { n++; return Reflect.get(t, k, r); } });
const NS = { prototype: P };
const o = { a: 1 };
let s = 0;
for (let i = 0; i < 3; i++) if (NS.prototype.hasOwnProperty.call(o, "a")) s++;
console.log(s, n);
const O = Object;
globalThis.Object = { prototype: P };
for (let i = 0; i < 2; i++) if (Object.prototype.hasOwnProperty.call(o, "b")) s++;
globalThis.Object = O;
console.log(s, n, Object.prototype.hasOwnProperty.call(o, "a"));
