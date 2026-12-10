// @ts-nocheck
// A getter on the global `Object`: each evaluation of the receiver runs it.
const O = Object;
let n = 0;
Object.defineProperty(globalThis, "Object", { get() { n++; return O; }, configurable: true });
const o = { a: 1 };
let s = 0;
for (let i = 0; i < 5; i++) { if (Object.prototype.hasOwnProperty.call(o, i & 1 ? "a" : "b")) s++; }
console.log(s, n);
