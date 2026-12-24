// The buffer of an array is moved with `transfer`, called through an untyped value.
const items = new Uint8Array(16);
for (let i = 0; i < items.length; i++) items[i] = i + 1;
function total(a: Uint8Array): number { let s = 0; for (let i = 0; i < 16; i++) s += a[i] ?? 100; return s; }
console.log(items.length, items[3], total(items));
const buffer: any = items.buffer;
const moved = buffer.transfer(4);
console.log(moved.byteLength, new Uint8Array(moved)[3]);
console.log(items.length, items[3], total(items));
let s = 0;
for (let i = 0; i < 16; i++) s += items[i] ?? 100;
console.log(s);
export {};
