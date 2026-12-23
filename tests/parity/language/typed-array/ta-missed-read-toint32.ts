// An Int8/Int16/Int32Array read that misses is `undefined`, and ToInt32 of it
// is 0. A local assigned from such reads and used only as an integer must give
// that 0 to every integer consumer: the bitwise operators, integer element
// stores, DataView setters, Math.imul, Math.clz32, element indexes.

const I = new Int32Array([-5, 0, 9, 2147483647, -2147483648]);
const S = new Int16Array([-300, 5, 7]);
const B = new Int8Array([-128, 127, 1]);

function or0(a: Int32Array, i: number, j: number): string {
  const o = new Uint32Array(1), p = new Int32Array(1), q = new Uint8ClampedArray(1);
  let e = a[i];
  if (j > 1) e = a[j];
  o[0] = e | 0;
  p[0] = e | 0;
  q[0] = e | 0;
  return o[0] + "," + p[0] + "," + q[0];
}
function shifts(a: Int32Array, i: number, j: number): string {
  const o = new Uint32Array(4), q = new Uint8ClampedArray(1);
  let e = a[i];
  if (j > 1) e = a[j];
  o[0] = e >> 0;
  o[1] = e >> 1;
  o[2] = e >>> 1;
  o[3] = e >>> 0;
  q[0] = e >>> 1;
  return o.join() + "," + q[0];
}
function masks(a: Int32Array, i: number, j: number): string {
  const o = new Int32Array(5);
  let e = a[i];
  if (j > 1) e = a[j];
  o[0] = e & -1;
  o[1] = e ^ 0;
  o[2] = 0 | e;
  o[3] = ~e;
  o[4] = -e | 0;
  return o.join();
}
function narrow(a: Int16Array, i: number, j: number): string {
  const o = new Int16Array(1), p = new Uint16Array(1), q = new Int8Array(1), r = new Uint8Array(1);
  let e = a[i];
  if (j > 1) e = a[j];
  o[0] = e >>> 1;
  p[0] = e >> 1;
  q[0] = e | 1;
  r[0] = e ^ 3;
  return o[0] + "," + p[0] + "," + q[0] + "," + r[0];
}
function plusOne(a: Int32Array, i: number, j: number): string {
  let e = a[i];
  if (j > 1) e = a[j];
  return String((e | 0) + 1);
}
function twice(a: Int32Array, i: number, j: number): number {
  let e = a[i];
  if (j > 1) e = a[j];
  return (e | 0) | 0;
}
function halves(a: Int8Array, i: number, j: number): number {
  let e = a[i];
  if (j > 1) e = a[j];
  return (e >> 1) + (e | 0);
}
function local(a: Int32Array, i: number, j: number): string {
  let e = a[i];
  if (j > 1) e = a[j];
  const x = e | 0, y = e >>> 0;
  return x + "," + y;
}
function view(a: Int32Array, i: number, j: number): string {
  const d = new DataView(new ArrayBuffer(16));
  let e = a[i];
  if (j > 1) e = a[j];
  d.setInt32(0, (e | 0) | 0);
  d.setUint32(4, e >>> 0);
  d.setInt16(8, (e | 0) + 1);
  d.setUint8(10, e);
  return d.getInt32(0) + "," + d.getUint32(4) + "," + d.getInt16(8) + "," + d.getUint8(10);
}
function math(a: Int32Array, i: number, j: number): string {
  const o = new Uint32Array(2);
  let e = a[i];
  if (j > 1) e = a[j];
  o[0] = Math.imul(e | 0, 3);
  o[1] = Math.clz32(e | 0);
  return o.join();
}
function sum(a: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    let e = a[i];
    if (i > 5) e = a[i - 1];
    s = (s + ((e >> 1) + 1)) | 0;
  }
  return s;
}
function compound(a: Int32Array, i: number, j: number): string {
  let x = 77, y = 77;
  let e = a[i];
  if (j > 1) e = a[j];
  x |= e;
  y ^= e;
  return x + "," + y;
}
function pick(a: Int32Array, i: number, j: number): string {
  let e = a[i];
  if (j > 1) e = a[j];
  switch ((e | 0) | 0) {
    case 0: return "zero";
    case -5: return "minus five";
    default: return "other";
  }
}
function table(a: Int32Array, t: number[], i: number, j: number): string {
  let e = a[i];
  if (j > 1) e = a[j];
  return t[e | 0] + "," + t[e & 1];
}
// Numbers that are no int32: NaN, the infinities and values past 2^32.
function wide(a: Float64Array, i: number, j: number): string {
  const o = new Uint32Array(3), d = new DataView(new ArrayBuffer(4));
  let e = a[i];
  if (j > 1) e = a[j];
  o[0] = e | 0;
  o[1] = e >>> 0;
  o[2] = ~e;
  d.setInt32(0, e | 0);
  return o.join() + "," + d.getInt32(0);
}

const T = [10, 11, 12];
for (const i of [0, 3, 7, -1]) {
  for (const j of [0, 2, 4, 99]) {
    console.log(i, j, or0(I, i, j), shifts(I, i, j), masks(I, i, j));
    console.log(narrow(S, i, j), plusOne(I, i, j), twice(I, i, j), halves(B, i, j), local(I, i, j));
    console.log(view(I, i, j), math(I, i, j), compound(I, i, j), pick(I, i, j), table(I, T, i, j));
  }
}
console.log(sum(I, 5), sum(I, 9));
const F = new Float64Array([-5.5, NaN, Infinity, -Infinity, 1e20, 4294967297.5, 3e9]);
for (let i = 0; i < 8; i++) console.log(wide(F, i, 0), wide(F, 0, i));
