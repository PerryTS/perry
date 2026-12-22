// Plain (non-Atomics) element reads and writes of typed-array views over a
// SharedArrayBuffer against the same views over an ArrayBuffer and against
// Node: every kind, offset views, out-of-bounds and odd keys, value
// coercions, loops that take each of the compiler's typed-array paths, and
// growable buffers. Each helper names its parameter's kind.
type Buf = ArrayBuffer | SharedArrayBuffer;
function fmt(v: unknown): string {
  return typeof v === "bigint" ? v + "n" : Object.is(v, -0) ? "-0" : String(v);
}
function i8(u: Int8Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] | 0); }
function u8(u: Uint8Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] | 0); }
function c8(u: Uint8ClampedArray, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] | 0); }
function i16(u: Int16Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] | 0); }
function u16(u: Uint16Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] | 0); }
function i32(u: Int32Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] | 0); }
function u32(u: Uint32Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] >>> 0); }
function f32(u: Float32Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] * 2); }
function f64(u: Float64Array, i: any, v: any): string { u[i] = v; return fmt(u[i]) + "/" + fmt(u[i] * 2); }
function i64(u: BigInt64Array, i: any, v: any): string { u[i] = v; return fmt(u[i]); }
function u64(u: BigUint64Array, i: any, v: any): string { u[i] = v; return fmt(u[i]); }
function any(u: any, i: any, v: any): string { u[i] = v; return fmt(u[i]); }

const VALUES: any[] = [0, -0, 1, -1, 3.7, -3.7, 127.5, 128, 255, 256, 65535.9, -32769, 2 ** 31, 2 ** 32 + 5,
  1e300, NaN, Infinity, "17", true, null, undefined, { valueOf: () => 42 }];
const BIGS: any[] = [0n, -1n, 2n ** 63n, 2n ** 64n + 9n, "12", true];
const KEYS: any[] = [0, 1, "1", -1, 1.5, -0, "-0", NaN, 99, 4294967295, "x"];

function tryIt(f: () => string): string {
  try {
    return f();
  } catch (e) {
    return (e as Error).constructor.name;
  }
}

function each(tag: string, make: (n: number) => Buf): void {
  const b = make(96);
  const views: [string, any, (u: any, i: any, v: any) => string, any[]][] = [
    ["i8", new Int8Array(b, 3, 9), i8, VALUES],
    ["u8", new Uint8Array(b, 5, 9), u8, VALUES],
    ["c8", new Uint8ClampedArray(b, 7, 9), c8, VALUES],
    ["i16", new Int16Array(b, 2, 5), i16, VALUES],
    ["u16", new Uint16Array(b, 6, 5), u16, VALUES],
    ["i32", new Int32Array(b, 4, 5), i32, VALUES],
    ["u32", new Uint32Array(b, 12, 5), u32, VALUES],
    ["f32", new Float32Array(b, 20, 5), f32, VALUES],
    ["f64", new Float64Array(b, 8, 5), f64, VALUES],
    ["i64", new BigInt64Array(b, 16, 5), i64, BIGS],
    ["u64", new BigUint64Array(b, 24, 5), u64, BIGS],
  ];
  for (const [name, view, write, values] of views) {
    const out: string[] = [];
    for (const v of values) out.push(tryIt(() => write(view, 1, v)));
    for (const k of KEYS) out.push(tryIt(() => write(view, k, values[2])));
    for (const v of values) out.push(tryIt(() => any(view, 2, v)));
    console.log(tag, name, out.join(" "));
    delete view["1.5"];
    delete view.x;
  }
  console.log(tag, Array.from(new Uint8Array(b)).join(","));
}
each("ab", (n) => new ArrayBuffer(n));
each("sab", (n) => new SharedArrayBuffer(n));

// Loops.
function fill(u: Uint32Array, n: number): void {
  for (let i = 0; i < n; i++) u[i] = Math.imul(i, 2654435761) >>> 0;
}
function sum(u: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + u[i]) >>> 0;
  return s;
}
function sumMasked(u: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + u[i & 63]) >>> 0;
  return s;
}
function sumF(u: Float64Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += u[i];
  return s;
}
function copy(a: Uint32Array, b: Uint32Array, n: number): void {
  for (let i = 0; i < n; i++) a[i] = b[i] + 1;
}
// One read, used both as an index and as a value.
function gather(u: Uint32Array, t: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = u[i & 63] & 31;
    s = (s + t[k] * 3 + k) | 0;
  }
  return s;
}
function search(u: Uint32Array, k: number): number {
  let lo = 0, hi = 64;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (u[m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
function bits(mask: Uint32Array, n: number): number {
  let c = 0;
  for (let i = 0; i < n; i++) if ((mask[i >>> 5] & (1 << (i & 31))) !== 0) c++;
  return c;
}
function crc(page: Uint8Array, table: Uint32Array, n: number): number {
  let c = -1;
  for (let i = 0; i < n; i++) c = (c >>> 8) ^ table[(c ^ page[i]) & 255];
  return c >>> 0;
}
function mixedLoads(u: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + Atomics.load(u, i & 63) + u[(i + 1) & 63]) >>> 0;
  return s;
}
function withCall(u: Uint32Array, n: number, f: (i: number) => void): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s + u[i & 63]) >>> 0;
    f(i);
  }
  return s;
}
function loops(tag: string, make: (n: number) => Buf): void {
  const buf = make(2048);
  const u = new Uint32Array(buf, 16, 64);
  const other = new Uint32Array(buf, 512, 64);
  const overlap = new Uint32Array(buf, 20, 64);
  const t = new Int32Array(buf, 1024, 32);
  for (let i = 0; i < 32; i++) t[i] = i * 7 - 40;
  fill(u, 64);
  copy(other, u, 64);
  const line: unknown[] = [sum(u, 64), sum(u, 40), sumMasked(u, 1000), sum(other, 64), gather(u, t, 500), mixedLoads(u, 300)];
  const f = new Float64Array(buf, 1280, 16);
  for (let i = 0; i < 16; i++) f[i] = i / 3 - 2;
  line.push(sumF(f, 16), sumF(f, 17));
  line.push(bits(u, 64 * 32), bits(other, 777), bits(overlap, 100));
  copy(overlap, u, 63);
  line.push(sum(u, 64), sum(overlap, 64));
  copy(u, overlap, 64);
  line.push(sum(u, 64));
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) table[i] = Math.imul(i, 0x04c11db7) >>> 0;
  line.push(crc(new Uint8Array(buf, 3, 999), table, 999));
  const sorted = new Uint32Array(buf, 1536, 64);
  for (let i = 0; i < 64; i++) sorted[i] = i * 5;
  line.push([0, 1, 5, 6, 200, 315, 316, 1e9].map((k) => search(sorted, k)).join("/"));
  line.push(withCall(u, 200, (i) => { u[i & 63] = i; }));
  line.push(sum(u, 65), sum([1, 2, 3] as any, 3));
  console.log(tag, line.map(fmt).join(" "));
}
loops("ab", (n) => new ArrayBuffer(n));
loops("sab", (n) => new SharedArrayBuffer(n));

// The kind of buffer changes between calls and inside one loop.
function alternate(views: Uint32Array[], n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const u: Uint32Array = views[i % views.length];
    u[1] = u[1] + i;
    s = (s + u[1]) >>> 0;
  }
  return s;
}
const mix = [new Uint32Array(4), new Uint32Array(new SharedArrayBuffer(16)), new Uint32Array(new ArrayBuffer(32), 8, 3)];
console.log("alternate", alternate(mix, 100), mix.map((m) => m[1]).join(","));

// Growable: the tracking view follows the length, a fixed view does not.
const g = new SharedArrayBuffer(16, { maxByteLength: 64 });
const gt = new Uint32Array(g), gf = new Uint32Array(g, 4, 3);
console.log("growable", u32(gt, 3, 9), u32(gt, 4, 9), u32(gf, 2, 5), sum(gt, 6), gt.length);
g.grow(32);
console.log("grown", u32(gt, 3, 9), u32(gt, 4, 9), u32(gf, 2, 5), u32(gf, 3, 5), sum(gt, 6), gt.length);

// A frozen empty view and a bagged view.
const bagged = new Uint32Array(new SharedArrayBuffer(16));
(bagged as any).note = "x";
console.log("bagged", u32(bagged, 1, 7), sum(bagged, 4), (bagged as any).note);
console.log("frozen", u32(Object.freeze(new Uint32Array(new SharedArrayBuffer(0))) as Uint32Array, 0, 1));

// DataView and Buffer accessors over shared memory.
function dvSum(dv: DataView, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + dv.getUint32(i, true) + dv.getUint16(i + 1)) >>> 0;
  return s;
}
const dvBuf = new SharedArrayBuffer(64);
const bytes = new Uint8Array(dvBuf);
for (let i = 0; i < 64; i++) bytes[i] = i * 37;
console.log("dataview", dvSum(new DataView(dvBuf), 60), dvSum(new DataView(dvBuf, 3), 50));
function bufSum(b: Buffer, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + b.readUInt32LE(i) + b.readUInt16BE(i + 1) + b[i]) >>> 0;
  return s;
}
console.log("buffer", bufSum(Buffer.from(dvBuf as any), 60), bufSum(Buffer.from(dvBuf as any, 5, 40), 36));
