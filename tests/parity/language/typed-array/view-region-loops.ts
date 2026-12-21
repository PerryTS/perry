// R-REGION-VIEW: counted loops over declared typed-array receivers that are views of an
// ArrayBuffer (any byteOffset) run in the call-free region; every case the region must
// refuse (detached, resizable, length-tracking, shared, out-of-bounds, bagged with a
// replaced `length`) keeps exact semantics.
function sum32(u: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = (s + u[i]) | 0; return s; }
function usum32(u: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = (s + u[i]) >>> 0; return s; }
function msum16(u: Int16Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = (s + u[i & 7]) | 0; return s; }
function lsum8(u: Uint8Array): number { let s = 0; for (let i = 0; i < u.length; i++) s = (s + u[i]) | 0; return s; }
function fsum64(u: Float64Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += u[i]; return s; }
function put32(u: Int32Array, n: number, v: number): void { for (let i = 0; i < n; i++) u[i] = v + i * 1000003; }
function copy8(d: Uint8Array, s: Uint8Array, n: number): void { for (let i = 0; i < n; i++) d[i] = s[i] + 1; }
function inc16(u: Uint16Array, n: number): void { for (let i = 0; i < n; i++) u[i] += 40000; }
function search(u: Uint32Array, lo: number, hi: number, key: number): number {
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
function searchMasked(u: Int32Array, x: number): number {
  const k = (x >>> 4) & 255;
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < k) lo = m + 1; else hi = m; }
  return lo;
}
function fill(ab: ArrayBuffer | SharedArrayBuffer): void {
  const b = new Uint8Array(ab);
  for (let i = 0; i < b.length; i++) b[i] = (i * 37 + 11) & 255;
}
function show(label: string, f: () => unknown): void {
  try { console.log(label, String(f())); } catch (e) { console.log(label, "threw", (e as Error).name); }
}

const ab = new ArrayBuffer(256); fill(ab);
for (const off of [0, 4, 8, 60, 252]) {
  const v = new Uint32Array(ab, off);
  show(`sum32@${off}`, () => sum32(v, v.length));
  show(`sum32@${off}+2`, () => sum32(v, v.length + 2));
  show(`usum32@${off}`, () => usum32(v, v.length));
  show(`search@${off}`, () => search(v, 0, v.length, 0x80000000));
}
show("fixed length view", () => sum32(new Uint32Array(ab, 12, 5), 5));
show("fixed length view past", () => sum32(new Uint32Array(ab, 12, 5), 7));
show("msum16@2", () => msum16(new Int16Array(ab, 2, 8), 100));
show("msum16 short", () => msum16(new Int16Array(ab, 2, 4), 100));
show("lsum8@3", () => lsum8(new Uint8Array(ab, 3, 50)));
show("fsum64@8", () => fsum64(new Float64Array(ab, 8, 4), 4));

// Stores through aliasing views of one buffer, in source order.
{
  const a = new ArrayBuffer(64); fill(a);
  const lo = new Uint8Array(a, 0, 32), hi = new Uint8Array(a, 1, 32);
  copy8(hi, lo, 32);
  show("copy forward overlap", () => Array.from(new Uint8Array(a, 0, 40)).join(" "));
  fill(a);
  copy8(lo, hi, 32);
  show("copy backward overlap", () => Array.from(new Uint8Array(a, 0, 40)).join(" "));
  const w = new Int32Array(a, 4, 6);
  put32(w, 6, -7);
  show("put32 via view", () => Array.from(new Uint8Array(a, 0, 32)).join(" "));
  const u16 = new Uint16Array(a, 2, 10);
  inc16(u16, 10);
  show("inc16 wraps", () => Array.from(u16).join(" "));
  show("int32 over u16 writes", () => Array.from(new Int32Array(a, 0, 8)).join(" "));
}

// Detached before the loop: length 0, reads are undefined, stores are dropped.
{
  const a = new ArrayBuffer(32); fill(a);
  const v = new Uint32Array(a, 8);
  const moved = a.transfer();
  show("detached sum", () => sum32(v, 4));
  show("detached usum", () => usum32(v, 4));
  show("detached length", () => v.length + ":" + v.byteOffset);
  show("detached put", () => { put32(new Int32Array(moved, 0, 2), 2, 5); return new Int32Array(moved, 0, 2).join(); });
  show("lsum8 detached", () => lsum8(new Uint8Array(moved)));
}

// Resizable buffers: tracking and fixed views, shrink past a fixed view.
{
  const r = new ArrayBuffer(64, { maxByteLength: 128 }); fill(r);
  const track = new Uint32Array(r, 8);
  const fixed = new Uint32Array(r, 8, 8);
  show("track before", () => sum32(track, track.length) + "/" + track.length);
  r.resize(128); fill(r);
  show("track grown", () => sum32(track, track.length) + "/" + track.length);
  r.resize(24);
  show("track shrunk", () => sum32(track, 10) + "/" + track.length);
  show("fixed out of bounds", () => sum32(fixed, 8) + "/" + fixed.length);
  r.resize(64);
  show("fixed back in bounds", () => sum32(fixed, 8) + "/" + fixed.length);
  show("lsum8 tracking", () => lsum8(new Uint8Array(r, 4)));
}

// Shared memory views keep their own path.
{
  const s = new SharedArrayBuffer(64); fill(s);
  const v = new Uint32Array(s, 4, 10);
  show("shared sum", () => sum32(v, 10));
  show("shared search", () => search(v, 0, 10, 0x40000000));
}

// A view with its own properties, or a replaced prototype `length`.
{
  const a = new ArrayBuffer(40); fill(a);
  const v = new Uint8Array(a, 4, 20);
  (v as unknown as { tag: number }).tag = 1;
  show("bagged lsum8", () => lsum8(v));
  const w = new Uint8Array(a, 4, 20);
  Object.setPrototypeOf(w, Object.create(Uint8Array.prototype, { length: { get() { return 3; } } }));
  show("replaced length", () => lsum8(w));
  const x = new Uint8Array(a, 4, 20);
  Object.defineProperty(x, "length", { value: 5 });
  show("own length", () => lsum8(x));
}

// Freezing a non-empty view throws; an empty one stays empty.
{
  const a = new ArrayBuffer(16);
  show("freeze view", () => Object.freeze(new Int32Array(a, 4, 2)));
  const e = Object.freeze(new Int32Array(a, 16));
  show("frozen empty put", () => { put32(e, 2, 1); return e.length; });
}

// Integer compare against a ranged binding, over owners and views.
{
  const owned = new Int32Array(300);
  for (let i = 0; i < owned.length; i++) owned[i] = i - 20;
  const a = new ArrayBuffer(1200 + 8);
  const view = new Int32Array(a, 8, 300);
  view.set(owned);
  for (const x of [0, 16, 4000, 0xffffffff, -1, 2.5, NaN]) {
    show(`searchMasked ${x}`, () => searchMasked(owned, x) + "/" + searchMasked(view, x));
  }
  const neg = new Int32Array([-5, -3, 0, 7]);
  show("search negatives", () => searchMasked(neg, 0) + "/" + searchMasked(neg, 0x70));
}

// Non-view receivers the declaration lies about.
show("plain array", () => sum32([1, 2, 3] as unknown as Uint32Array, 3));
show("wrong kind view", () => sum32(new Int8Array(ab, 1, 9) as unknown as Uint32Array, 9));
show("wrong kind owner", () => sum32(new Float32Array([1.5, 2.5]) as unknown as Uint32Array, 2));
show("null", () => sum32(null as unknown as Uint32Array, 1));
