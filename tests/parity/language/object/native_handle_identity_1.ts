// #10821 -- object identity for native-handle receivers.
const a: any = new TextEncoder();
const b: any = new TextEncoder();
console.log(a === b, Object.is(a, b), a === a);
const m = new Map([[a, "one"], [b, "two"]]);
console.log(m.size, m.get(a), m.get(b));
console.log(new Set([a, b]).size);
const wm = new WeakMap();
wm.set(a, "A");
console.log(wm.get(b), wm.get(a));
console.log([a].indexOf(b), [a].indexOf(a));
const d1: any = new TextDecoder();
const d2: any = new TextDecoder();
console.log(d1 === d2, d1 === d1);
