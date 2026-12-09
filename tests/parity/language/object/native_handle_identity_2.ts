// #10821 -- object identity for native-handle receivers.
const d: any = new TextDecoder("latin1");
const holder: any = { d };
const viaField = holder.d;
const viaFn = ((x: any) => x)(d);
const viaArray = [d][0];
console.log(viaField === d, viaFn === d, viaArray === d);
const m = new Map();
m.set(d, "state");
console.log(m.get(viaField), m.get(viaFn), m.get(viaArray), m.size);
const wm = new WeakMap();
wm.set(d, "private");
console.log(wm.get(viaField));
// identity must survive a collection, and so must the registry entry
let sink = 0;
for (let i = 0; i < 200000; i++) { const o = { a: i }; sink += o.a; }
console.log(viaField === d, d.encoding, sink);
