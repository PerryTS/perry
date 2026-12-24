// A byte stream takes an array through a method named at run time.
const items = new Uint8Array(16);
for (let i = 0; i < items.length; i++) items[i] = i + 1;
function total(a: Uint8Array): number { let s = 0; for (let i = 0; i < 16; i++) s += a[i] ?? 100; return s; }
console.log(items.length, items[3], total(items));
let controller: any;
new ReadableStream({ type: "bytes", start(c: any) { controller = c; } } as any);
const name = ["en", "queue"].join("");
controller[name](items);
console.log(items.length, items[3], total(items));
let s = 0;
for (let i = 0; i < 16; i++) s += items[i] ?? 100;
console.log(s);
export {};
