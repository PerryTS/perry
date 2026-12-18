// R-DV-READONLY attacks (perry-wpfacts dv_watch.rs): a view's `.buffer`
// that only feeds `new DataView(..)` keeps the view proven while the
// DataView only reads. Every case writes and reads a subarray view `v` of an
// owner in one loop while a DataView over `v.buffer` is read; each other case
// reaches the buffer through the DataView (a set, a transfer, an escape, a
// program DataView, a resizable buffer, Node's `parent`) and must stay
// correct. Each prints a checksum; compared with node, plain and with
// PERRY_VERIFY_FACTS=1. Only A1, A11 and A12 are proven views. A7 (the
// `buffer` getter called on the DataView) is dv-readonly-getter.ts and A8
// (a program DataView.prototype method) dv-readonly-proto.ts.
// Every case has its own owner birth: a view's roots are its owner's
// template, so one shared birth would open every case at once.
function fill(u: Uint8Array, k: number): void {
  for (let i = 0; i < u.length; i++) u[i] = (i * k + 1) & 255;
}
function show(label: string, ...xs: unknown[]): void {
  console.log(label, xs.join(" "));
}

// A1: read-only DataView beside a written view (proven).
function a1(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) {
    v[i] = (v[i] + i * 7) & 255;
    s = (s * 31 + dv.getUint32(i) + v[i]) >>> 0;
  }
  return s + dv.byteLength + dv.byteOffset;
}
{
  const u = new Uint8Array(64);
  fill(u, 3);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  show("A1", a1(v, dv), u[8], u[39]);
}

// A2: a set through the DataView after the loop, in another function.
function a2(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) {
    v[i] = (v[i] + i) & 255;
    s = (s * 31 + dv.getUint32(i) + v[i]) >>> 0;
  }
  return s;
}
function a2set(dv: DataView, x: number): void {
  dv.setUint32(0, x);
}
{
  const u = new Uint8Array(64);
  fill(u, 5);
  const v = u.subarray(4, 36);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  const s1 = a2(v, dv);
  a2set(dv, 0xdeadbeef);
  show("A2", s1, a2(v, dv), v[0], v[3]);
}

// A3: a set through an alias and through a parameter.
function a3loop(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) s = (s * 31 + dv.getUint8(i) + v[i]) >>> 0;
  return s;
}
function a3param(d: DataView): void {
  d.setUint8(2, 77);
}
{
  const u = new Uint8Array(64);
  fill(u, 7);
  const v = u.subarray(16, 48);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  const d2 = dv;
  d2.setUint8(1, 99);
  a3param(dv);
  show("A3", a3loop(v, dv), v[1], v[2], u[17], u[18]);
}

// A4: DataView.prototype.setUint8.call(dv, ..).
function a4loop(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) s = (s * 31 + dv.getUint16(i) + v[i]) >>> 0;
  return s;
}
{
  const u = new Uint8Array(64);
  fill(u, 9);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  DataView.prototype.setUint8.call(dv, 0, 1);
  show("A4", a4loop(v, dv), v[0], u[8]);
}

// A5: the DataView's buffer is transferred in the middle of the loop.
function a5(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) {
    if (i === 9) (dv.buffer as any).transfer();
    s = (s * 31 + (v[i] | 0)) >>> 0;
  }
  return s;
}
{
  const u = new Uint8Array(64);
  fill(u, 11);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  show("A5", a5(v, dv), v.length, u.length);
}

// A6: the DataView reaches unknown code, which writes through it.
function a6loop(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) s = (s * 31 + dv.getInt8(i) + v[i]) >>> 0;
  return s;
}
{
  const u = new Uint8Array(64);
  fill(u, 13);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  const f = new Function("d", "d.setUint8(3, 201); return d.getUint8(3);");
  show("A6", f(dv), a6loop(v, dv), v[3]);
}

// A9: a module class named DataView that writes through the buffer.
{
  class DataView {
    constructor(b: ArrayBuffer) {
      new Uint8Array(b)[0] = 9;
    }
  }
  function a9loop(v: Uint8Array): number {
    let s = 0;
    for (let i = 0; i < 28; i++) s = (s * 31 + v[i]) >>> 0;
    return s;
  }
  const u = new Uint8Array(32);
  fill(u, 17);
  const v = u.subarray(0, 28);
  new DataView(v.buffer);
  show("A9", a9loop(v), u[0]);
}

// A10: a DataView over a resizable buffer that shrinks; a growable SAB.
{
  const ab = new (ArrayBuffer as any)(16, { maxByteLength: 64 }) as ArrayBuffer;
  const t = new Uint8Array(ab);
  for (let i = 0; i < t.length; i++) t[i] = i * 3;
  const dv = new DataView(t.buffer);
  let s = 0;
  for (let i = 0; i < 12; i++) s += dv.getUint8(i) + t[i];
  (ab as any).resize(4);
  let r = "ok";
  try {
    dv.getUint8(10);
  } catch (e) {
    r = (e as Error).name;
  }
  show("A10", s, t.length, r);
  const sab = new (SharedArrayBuffer as any)(8, { maxByteLength: 32 }) as SharedArrayBuffer;
  const st = new Uint8Array(sab);
  const sdv = new DataView(st.buffer);
  (sab as any).grow(16);
  sdv.setUint8(12, 5);
  show("A10g", st.length, sdv.byteLength, new Uint8Array(sab)[12]);
}

// A11: a byteOffset read alone (no buffer read) keeps the view proven.
function a11(v: Uint8Array, off: number): number {
  let s = off;
  for (let i = 0; i < v.length; i++) {
    v[i] = (v[i] ^ 0x5a) & 255;
    s = (s * 31 + v[i]) >>> 0;
  }
  return s;
}
{
  const u = new Uint8Array(64);
  fill(u, 19);
  const v = u.subarray(12, 44);
  show("A11", a11(v, v.byteOffset), u[12]);
}

// A12: getBigUint64 (allocates) inside the loop.
function a12(v: Uint8Array, dv: DataView): string {
  let s = 0n;
  let t = 0;
  for (let i = 0; i < 24; i++) {
    v[i] = (v[i] + 1) & 255;
    s += dv.getBigUint64(i);
    t = (t * 31 + v[i]) >>> 0;
  }
  return (s & 0xffffffffffffn).toString() + ":" + t;
}
{
  const u = new Uint8Array(64);
  fill(u, 21);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  show("A12", a12(v, dv));
}

// A13: a Buffer's byteOffset is read, then its memory is reached only
// through Node's `parent` (the ArrayBuffer), which is transferred mid-loop.
function a13(b: Uint8Array, p: any): number {
  let s = 0;
  for (let i = 0; i < 16; i++) {
    if (i === 6) p.transfer();
    s = (s * 31 + (b[i] | 0)) >>> 0;
  }
  return s;
}
{
  const own = Buffer.alloc(32);
  for (let i = 0; i < own.length; i++) own[i] = i * 5;
  const b = own.subarray(4, 20);
  const off = b.byteOffset;
  show("A13", off, a13(b, (b as any).parent), b.length);
}
