// R-U8-ARITH: integer element arithmetic stored into an integer typed array
// is computed in i32. Every store below must equal node's: ToUint8 / ToInt16
// of the Number value, with an out-of-bounds read (undefined -> NaN -> 0),
// a detached source (length 0), negative and wide results, and a
// Uint8ClampedArray target (clamps; the lane refuses it).
function sub(src: Uint8Array, out: Uint8Array, bpp: number): number {
  let p = 0;
  // i from 0: src[i - bpp] is undefined for the first bpp bytes (NaN -> 0).
  for (let i = 0; i < src.length; i++) out[p++] = src[i] - src[i - bpp];
  return p;
}
function avg(src: Uint8Array, prev: Uint8Array, out: Uint8Array, bpp: number): void {
  for (let i = 0; i < src.length + 2; i++) out[i] = src[i] - ((src[i - bpp] + prev[i]) >> 1);
}
function mix(src: Uint8Array, out: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < src.length; i++) {
    out[i] = src[i] + src[i + 1]; // up to 510 -> low 8 bits; last i: NaN -> 0
    s = (s * 31 + out[i]) | 0;
    out[i] = (src[i] + 3) & 0x7f;
    s = (s * 31 + out[i]) | 0;
    out[i] = (src[i] - 300) >>> 1; // negative operand: not the lane; ToUint8 of a big Number
    s = (s * 31 + out[i]) | 0;
    out[i] = (src[i] << 4) ^ src[i];
    s = (s * 31 + out[i]) | 0;
  }
  return s;
}
function wide(src: Int8Array, out: Int16Array): number {
  let s = 0;
  for (let i = 0; i < src.length; i++) {
    out[i] = src[i] * 1 - src[i + 1] - 40000; // Mul: not the lane
    s = (s * 31 + out[i]) | 0;
    out[i] = src[i] - src[i + 1] - 32700;
    s = (s * 31 + out[i]) | 0;
  }
  return s;
}
function clamped(src: Uint8Array, out: Uint8ClampedArray): number {
  let s = 0;
  for (let i = 0; i < src.length; i++) {
    out[i] = src[i] - src[i + 1];
    s = (s * 31 + out[i]) | 0;
    out[i] = src[i] + src[i + 2];
    s = (s * 31 + out[i]) | 0;
  }
  return s;
}
function valueOf(src: Uint8Array, out: Uint8Array): string {
  const parts: number[] = [];
  for (let i = 0; i < 4; i++) {
    const r = (out[i] = src[i] - src[i + 3]);
    parts.push(r);
  }
  // A value that is not an exact int: the Number lane's conversion.
  for (let i = 0; i < 4; i++) parts.push((out[i] = src[i] * 0.5 + 1.5), out[i]);
  parts.push((out[0] = -1), out[0], (out[1] = 256), out[1], (out[2] = NaN), out[2], (out[3] = 1.5), out[3]);
  return parts.join(',');
}
let fired = 0;
function detachOnce(a: Uint8Array): number {
  if (fired) return 0;
  fired = 1;
  a.buffer.transfer();
  return 1;
}
function detachMid(src: Uint8Array, out: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < 16; i++) {
    if (i === 5) s += detachOnce(src);
    out[i] = src[i] - src[i + 1];
    s = (s * 31 + out[i]) | 0;
  }
  return s;
}
function sum(a: ArrayLike<number>): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s * 31 + a[i]) | 0;
  return s;
}
const N = 37;
const src = new Uint8Array(N);
const prev = new Uint8Array(N);
for (let i = 0; i < N; i++) {
  src[i] = (i * 73 + 11) & 255;
  prev[i] = (i * 41 + 200) & 255;
}
const out = new Uint8Array(N + 8);
console.log('sub', sub(src, out, 3), sum(out));
avg(src, prev, out, 4);
console.log('avg', sum(out));
console.log('mix', mix(src, out), sum(out));
const s8 = new Int8Array(N);
for (let i = 0; i < N; i++) s8[i] = (i * 57 - 100) | 0;
const o16 = new Int16Array(N);
console.log('wide', wide(s8, o16), sum(o16));
const oc = new Uint8ClampedArray(N);
console.log('clamped', clamped(src, oc), sum(oc));
console.log('value', valueOf(src, out));
const d = new Uint8Array(16);
for (let i = 0; i < 16; i++) d[i] = i * 9;
const od = new Uint8Array(16);
console.log('detach', detachMid(d, od), sum(od), d.length);
