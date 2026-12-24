// A DataView over the same memory gives the memory away.
const items = new Uint8Array(16);
for (let i = 0; i < items.length; i++) items[i] = i + 1;
function total(a: Uint8Array): number { let s = 0; for (let i = 0; i < 16; i++) s += a[i] ?? 100; return s; }
console.log(items.length, items[3], total(items));
const view = new DataView(items.buffer);
const under: any = view.buffer;
structuredClone(under, { transfer: [under] });
console.log(items.length, items[3], total(items));
let s = 0;
for (let i = 0; i < 16; i++) s += items[i] ?? 100;
console.log(s);
export {};
