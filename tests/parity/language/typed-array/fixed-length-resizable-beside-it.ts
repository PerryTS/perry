// An array over a resizable buffer beside one whose length stays.
const items = new Uint8Array(16);
for (let i = 0; i < items.length; i++) items[i] = i + 1;
const buffer: any = new (ArrayBuffer as any)(16, { maxByteLength: 32 });
const window = new Uint8Array(buffer);
const total = (a: Uint8Array) => { let s = 0; for (let i = 0; i < 24; i++) s += a[i] ?? 100; return s; };
for (const size of [16, 8, 32, 0, 24]) {
  buffer.resize(size);
  for (let i = 0; i < 24; i++) window[i] = i + size;
  console.log(size, window.length, window[9], total(window), items.length, items[3], total(items));
}
export {};
