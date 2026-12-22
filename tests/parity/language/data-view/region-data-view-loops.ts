// Counted loops and bisections over a DataView: field reads at masked and
// scaled offsets, stores, both byte orders, and every way out of the
// call-free copy (bounds, detach, resize, shared storage, own properties, a
// patched prototype, a subclass, a rebinding, a callback in the loop).
function show(label: string, f: () => unknown): void {
  try {
    const v = f();
    console.log(label, Object.is(v, -0) ? "-0" : v);
  } catch (e) {
    // Perry words the TypeError of a detached or shrunk view differently.
    console.log(label, (e as Error).name, e instanceof RangeError ? e.message : "");
  }
}
function filled(n: number, opts?: { maxByteLength: number }): ArrayBuffer {
  const b = opts ? new ArrayBuffer(n, opts) : new ArrayBuffer(n);
  const u = new Uint8Array(b);
  for (let i = 0; i < n; i++) u[i] = (i * 131 + 7) & 255;
  return b;
}
function bytes(b: ArrayBufferLike): string {
  return Array.from(new Uint8Array(b)).join(",");
}

function rows(dv: DataView, seed: number, n: number): number {
  let x = seed, s = 0;
  for (let i = 0; i < n; i++) {
    x = (Math.imul(x, 1103515245) + 12345) >>> 0;
    const row = ((x >>> 8) & 7) << 5;
    s = (s + (dv.getUint32(row + 12, true) ^ dv.getUint32(row + 16, true))) >>> 0;
  }
  return s;
}
function ints(dv: DataView, o: number, n: number): string {
  let a = 0, b = 0, c = 0, d = 0;
  for (let i = 0; i < n; i++) {
    a = (Math.imul(a, 31) + dv.getInt8(o + i * 8) + dv.getUint8(o + i * 8 + 1)) | 0;
    b = (Math.imul(b, 31) + dv.getInt16(o + i * 8, true) + dv.getInt16(o + 8 * i)) | 0;
    c = (Math.imul(c, 31) + dv.getUint16(o + i * 8 + 1, false) - dv.getUint16(o + i * 8, true)) | 0;
    d = (Math.imul(d, 31) + dv.getInt32(o + i * 8, true) + dv.getUint32(o + i * 8 + 3)) | 0;
  }
  return [a, b, c, d].join("/");
}
function floats(dv: DataView, o: number, n: number): string {
  let s = 0, nan = 0;
  for (let i = 0; i < n; i++) {
    const v = dv.getFloat32(o + i * 8, true) + dv.getFloat64(o + i * 8, false);
    if (v !== v) nan++;
    else s += v;
  }
  return s + "/" + nan;
}
function wide(dv: DataView, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    let t = 0;
    for (let j = 0; j < 16; j++) t += dv.getUint32(4 * j, true);
    s += t;
  }
  return s;
}
function put(dv: DataView, o: number, n: number, v: number): void {
  for (let i = 0; i < n; i++) {
    dv.setUint32(o + i * 16, v + i, true);
    dv.setInt16(o + i * 16 + 4, v * 3 - i);
    dv.setUint8(o + i * 16 + 6, v + i * 77);
    dv.setInt8(o + i * 16 + 7, i - v);
    dv.setFloat32(o + i * 16 + 8, v / 3 + i, false);
    dv.setUint16(o + i * 16 + 12, v ^ i, true);
    dv.setInt32(o + i * 16 + 12, v + i);
  }
}
function put64(dv: DataView, o: number, n: number, v: number): void {
  for (let i = 0; i < n; i++) dv.setFloat64(o + i * 8, v * 1.25 + i / 3, true);
}
// Each store is read by the next iteration.
function chain(dv: DataView, n: number): void {
  for (let i = 0; i < n; i++) dv.setUint32(i * 3 + 1, dv.getUint32(i * 3, true) + 1);
}
function copy(d: DataView, u: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) d.setUint8(i, u[i] + 1);
}
function swap(d: DataView, s: DataView, n: number): void {
  for (let i = 0; i < n; i++) d.setUint32(i * 4, s.getUint32(i * 4, true));
}
function lower(dv: DataView, g: number, n: number, k: number): number {
  let lo = 0, hi = n;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (dv.getUint32(g + 4 + 8 * m, true) < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
function one(dv: DataView, o: number, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += dv.getUint16(o, true);
  return s;
}
function called(dv: DataView, n: number, at: number, f: () => void): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === at) f();
    s = (s + dv.getUint16(i * 2, true)) | 0;
  }
  return s;
}
function rebound(a: DataView, b: DataView, n: number): number {
  let dv = a, s = 0;
  for (let i = 0; i < n; i++) {
    s = (s * 3 + dv.getUint8(i)) | 0;
    dv = i & 1 ? a : b;
  }
  return s;
}
function hash(u: Uint8Array, n: number): number {
  let h = 7;
  for (let i = 0; i < n; i++) h = Math.imul(h ^ u[i], 16777619);
  return h;
}
function product(u: Uint8Array, n: number, k: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + Math.imul(u[i], k);
  return s;
}

const plain = new DataView(filled(300));
const inner = new DataView(filled(300), 3, 290);
for (const [name, dv] of [["owner", plain], ["inner", inner]] as [string, DataView][]) {
  show(name + " rows", () => rows(dv, 12345, 1000));
  show(name + " ints", () => ints(dv, 1, 30));
  show(name + " floats", () => floats(dv, 0, 30));
  show(name + " wide", () => wide(dv, 50));
  show(name + " none", () => ints(dv, 100000, 0));
}

// The last byte an access may touch, one past it, and offsets ToIndex
// converts or refuses.
const edge = new DataView(filled(64));
show("fits", () => ints(edge, 1, 7) + one(edge, 62, 3));
show("past", () => ints(edge, 2, 8));
for (const o of [63, -1, -0, 1.9, NaN, -0.5, 2 ** 31, 2 ** 53, Infinity]) show("at " + o, () => one(edge, o, 3));
show("a page short", () => rows(edge, 1, 100));

// A store that runs out of the view keeps what it wrote before.
for (const [o, n, v] of [[0, 4, 5], [1, 3, -70000], [0, 5, 4294967295], [3, 4, 0.7], [0, 4, NaN], [0, 2, 1e20], [-1, 2, 3]]) {
  const b = new ArrayBuffer(64);
  show("put " + o + " " + n + " " + v, () => put(new DataView(b), o, n, v));
  console.log(bytes(b));
  const c = new ArrayBuffer(41);
  show("put64", () => put64(new DataView(c, 1), o, n, v));
  console.log(bytes(c));
}
{
  const b = filled(64);
  chain(new DataView(b), 20);
  console.log("chain", bytes(b));
  const u = new Uint8Array(b);
  copy(new DataView(b, 1), u, 60);
  console.log("overlap", bytes(b));
  const d = new ArrayBuffer(64);
  copy(new DataView(d), u, 64);
  swap(new DataView(d, 0, 32), new DataView(b, 4), 8);
  console.log("apart", bytes(d));
  swap(new DataView(b, 2), new DataView(b), 12);
  console.log("same buffer", bytes(b));
}
{
  const b = new ArrayBuffer(8 * 100 + 8);
  const d = new DataView(b);
  for (let i = 0; i < 100; i++) d.setUint32(8 + 8 * i, i * 40000000, true);
  for (const k of [0, 1, 40000000, 2 ** 31, 2 ** 31 + 0.5, 1e12, NaN, -3]) show("lower " + k, () => lower(d, 4, 100, k));
  show("lower short", () => lower(d, 400, 100, 2 ** 40));
}

// The receiver leaves the call-free copy.
{
  const b = filled(300);
  const dv = new DataView(b);
  b.transfer();
  show("detached", () => rows(dv, 1, 10));
  show("detached, no trip", () => rows(dv, 1, 0));
  const r = filled(300, { maxByteLength: 600 });
  const tracking = new DataView(r), fixed = new DataView(r, 0, 290);
  show("resizable", () => [rows(tracking, 1, 100), rows(fixed, 1, 100)].join());
  r.resize(270);
  show("shrunk tracking", () => rows(tracking, 1, 100));
  show("shrunk fixed", () => rows(fixed, 1, 100));
  r.resize(600);
  show("grown", () => [rows(tracking, 1, 100), rows(fixed, 1, 100)].join());
  const sab = new SharedArrayBuffer(300);
  new Uint8Array(sab).set(new Uint8Array(filled(300)));
  show("shared", () => rows(new DataView(sab), 1, 100));
  const grow = new SharedArrayBuffer(300, { maxByteLength: 400 });
  show("growable", () => rows(new DataView(grow), 1, 100));
}
for (const at of [0, 3, 9]) {
  let b = filled(64, { maxByteLength: 64 });
  show("resize in loop " + at, () => called(new DataView(b), 20, at, () => b.resize(10)));
  b = filled(64);
  show("detach in loop " + at, () => called(new DataView(b), 20, at, () => b.transfer()));
}
show("rebound", () => rebound(plain, inner, 50));
show("frozen", () => {
  const dv = Object.freeze(new DataView(filled(300)));
  put(dv, 0, 4, 9);
  return rows(dv, 5, 100);
});
show("null", () => rows(null as unknown as DataView, 1, 3));
show("null, no trip", () => rows(null as unknown as DataView, 1, 0));
show("typed array", () => rows(new Uint8Array(300) as unknown as DataView, 1, 3));
show("string count", () => rows(plain, 1, "12" as unknown as number));
show("own accessor", () => {
  const dv = new DataView(filled(300));
  (dv as any).getUint32 = (o: number) => o;
  return rows(dv, 1, 20);
});
class Sub extends DataView {
  getUint32(o: number, le?: boolean): number {
    return super.getUint32(o, le) & 15;
  }
}
class Plain extends DataView {}
show("subclass", () => rows(new Sub(filled(300)), 1, 20));
show("plain subclass", () => rows(new Plain(filled(300)), 1, 20));

const u8 = new Uint8Array(filled(200));
show("hash", () => hash(u8, 200));
show("hash past", () => hash(u8, 201));
for (const k of [3, -1, 0, 2 ** 32 + 5, 1.9, NaN, Infinity]) show("product " + k, () => product(u8, 200, k));
show("product string", () => product(u8, 3, "7" as unknown as number));

// Last: the prototype stays patched for a while.
const get = DataView.prototype.getUint32;
show("patched in loop", () => {
  let s = 0;
  for (let k = 0; k < 3; k++) {
    s += rows(plain, k, 20);
    DataView.prototype.getUint32 = function (this: DataView, o: number, le?: boolean) {
      return get.call(this, o, le) >>> 3;
    };
  }
  return s;
});
show("patched", () => rows(plain, 1, 20));
DataView.prototype.getUint32 = get;
show("restored", () => rows(plain, 1, 20));
