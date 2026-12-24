// Typed arrays whose length and storage never change, next to ones whose
// buffer is detached, resized, exposed or replaced: every read and write past
// the current length is `undefined` or ignored.
const out: string[] = [];
function sum(a: Uint32Array, from: number, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[from + i];
  return s;
}
function put(a: Uint32Array, k: number, v: number): string {
  a[k] = v;
  return a[k] + "," + a[k + 1] + "," + a.length;
}
function lower(a: Uint32Array, g: number, k: number): number {
  let lo = 0, hi = a[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (a[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
// 4,096 bytes stay behind the header, one element more does not.
function sizes(): void {
  const none = new Uint32Array(0), small = new Uint32Array(1024), big = new Uint32Array(1025);
  for (let i = 0; i < 1030; i++) { small[i] = i; big[i] = i * 2; none[i] = 1; }
  out.push([sum(small, 1000, 24), sum(small, 1000, 25), sum(big, 1000, 25), sum(big, 1000, 26), none[0], none.length].join());
  out.push(put(small, 1023, 7), put(small, 1024, 7), put(big, 1024, 7), put(big, 1025, 7), put(small, -1, 7), put(small, 0.5, 7), put(big, NaN, 7), put(big, 4294967296, 7));
}
function kinds(): void {
  const u8 = new Uint8Array(4096), i8 = new Int8Array(4097), c8 = new Uint8ClampedArray(9), i16 = new Int16Array(2049), f32 = new Float32Array(1024), f64 = new Float64Array(513);
  for (let i = -1; i < 4100; i++) { u8[i] = i; i8[i] = i; c8[i] = i * 40; i16[i] = -i; f32[i] = i / 2; f64[i] = i / 4; }
  out.push([u8[4095], u8[4096], i8[4096], i8[4097], c8[8], c8[9], i16[2048], i16[2049], f32[1023], f32[1024], f64[512], f64[513]].join());
}
function tree(): void {
  const pages = new Uint32Array(1 << 14);
  pages[4096 + 1] = 5;
  for (let i = 0; i < 5; i++) pages[4096 + 4 + 2 * i] = i * 10;
  out.push([lower(pages, 4096, 25), lower(pages, 4096, 0), lower(pages, 4096, 99), lower(pages, 16383, 1), lower(pages, 1e9, 1), lower(pages, -4, 1)].join());
}
function transferred(): void {
  const a = new Uint32Array(8).fill(3), b = new Uint32Array(2000).fill(2);
  out.push(sum(a, 0, 8) + "," + sum(b, 0, 2000));
  const moved = a.buffer.transfer();
  out.push(a.length + "," + sum(a, 0, 8) + "," + put(a, 1, 5) + "," + moved.byteLength);
  structuredClone(b, { transfer: [b.buffer] });
  out.push(b.length + "," + sum(b, 0, 9) + "," + put(b, 1, 5) + "," + lower(b, 0, 1));
}
function posted(): void {
  const a = new Uint32Array(1500).fill(4);
  const { port1, port2 } = new MessageChannel();
  port1.postMessage(a, [a.buffer]);
  out.push(a.length + "," + sum(a, 0, 3) + "," + put(a, 0, 1));
  port1.close();
  port2.close();
}
function resizable(): void {
  const buf = new ArrayBuffer(32, { maxByteLength: 8192 });
  const whole = new Uint32Array(buf), part = new Uint32Array(buf, 0, 8);
  whole.fill(1);
  buf.resize(8192);
  out.push(whole.length + "," + part.length + "," + put(whole, 2047, 9) + "," + sum(part, 0, 9));
  buf.resize(16);
  out.push(whole.length + "," + part.length + "," + put(whole, 4, 9) + "," + sum(part, 0, 2));
}
function memory(): void {
  const mem = new WebAssembly.Memory({ initial: 1, maximum: 3 });
  const view = new Uint32Array(mem.buffer);
  view[16383] = 6;
  out.push(view.length + "," + put(view, 16383, 8));
  mem.grow(1);
  out.push(view.length + "," + put(view, 0, 8) + "," + new Uint32Array(mem.buffer)[16383]);
}
let shared = new Uint32Array(6);
function swap(n: number): void { shared = new Uint32Array(n).fill(n); }
function reads(k: number): string {
  const before = shared[k];
  swap(k + 2);
  return before + "," + shared[k] + "," + shared[k + 2] + "," + shared.length;
}
function escaped(run: (a: Uint32Array) => void): void {
  const a = new Uint32Array(1100).fill(5);
  run(a);
  out.push(a.length + "," + sum(a, 0, 4) + "," + put(a, 1099, 2));
}
const calls: ((a: Uint32Array) => void)[] = [() => {}, (a) => { a[0] = 1; }, (a) => { a.buffer.transfer(4400); }, (a) => { structuredClone(a.buffer, { transfer: [a.buffer] }); }];
function pressure(): void {
  const tiny = new Uint32Array(3), wide = new Uint32Array(5000);
  let keep: number[][] = [];
  for (let i = 0; i < 60000; i++) {
    keep.push([i, i + 1]);
    if (keep.length > 500) keep = [];
    tiny[i % 4] = i;
    wide[i % 5001] += i;
  }
  out.push(tiny.join() + "," + wide[0] + "," + wide[4999] + "," + wide[5000] + "," + keep.length);
}
sizes();
kinds();
tree();
transferred();
posted();
resizable();
memory();
for (const k of [0, 3, 5, 6, 2000]) out.push(reads(k));
for (const c of calls) escaped(c);
pressure();
console.log(out.join("\n"));
