// The buffer of an array is read by a key made at run time and given away.
const items = new Uint8Array(16);
for (let i = 0; i < items.length; i++) items[i] = i + 1;
function total(a: Uint8Array): number { let s = 0; for (let i = 0; i < 16; i++) s += a[i] ?? 100; return s; }
console.log(items.length, items[3], total(items));
const key = ["buf", "fer"].join("");
const source: any = items;
const given: any = source[key];
structuredClone(given, { transfer: [given] });
console.log(items.length, items[3], total(items));
let s = 0;
for (let i = 0; i < 16; i++) s += items[i] ?? 100;
console.log(s);
export {};
