// R-TA-I32-LEAF: typed-array element reads as operands of the bitwise
// operators, per element kind, in range, out of range, negative and
// fractional keys. Each kind has its own functions so every site sees one
// owner kind.

function bitsInt8(): string {
  const a = new Int8Array(8);
  const src = [0, 1, -1, 127, -128, 100, -100, 64];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Int8Array", bitsInt8());

function bitsUint8(): string {
  const a = new Uint8Array(8);
  const src = [0, 1, 255, 128, 127, 200, 17, 64];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Uint8Array", bitsUint8());

function bitsUint8Clamped(): string {
  const a = new Uint8ClampedArray(8);
  const src = [0, 1, 255, 128, 127, 200, 17, 64];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Uint8ClampedArray", bitsUint8Clamped());

function bitsInt16(): string {
  const a = new Int16Array(8);
  const src = [0, 1, -1, 32767, -32768, 1000, -1000, 4096];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Int16Array", bitsInt16());

function bitsUint16(): string {
  const a = new Uint16Array(8);
  const src = [0, 1, 65535, 32768, 32767, 50000, 17, 4096];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Uint16Array", bitsUint16());

function bitsInt32(): string {
  const a = new Int32Array(8);
  const src = [0, 1, -1, 2147483647, -2147483648, 123456789, -123456789, 65536];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Int32Array", bitsInt32());

function bitsUint32(): string {
  const a = new Uint32Array(8);
  const src = [0, 1, 4294967295, 2147483648, 2147483647, 3000000000, 17, 65536];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Uint32Array", bitsUint32());

function bitsFloat32(): string {
  const a = new Float32Array(8);
  const src = [0, -0, 1.5, -1.5, 3e9, -3e9, NaN, Infinity];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Float32Array", bitsFloat32());

function bitsFloat64(): string {
  const a = new Float64Array(8);
  const src = [0, -0, 2.75, -2.75, 4294967296.5, -2147483649, NaN, -Infinity];
  for (let i = 0; i < 8; i++) a[i] = src[i];
  const r: number[] = [];
  for (let i = 0; i < 8; i++) {
    r.push(a[i] | 0, a[i] >>> 0, a[i] & 0xff, a[i] ^ -1, a[i] << 3, a[i] >> 1, ~a[i]);
  }
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s + (a[i] | 0)) | 0;
  r.push(s);
  r.push(a[8] | 0, a[-1] | 0, a[100] >>> 0, a[1.5] | 0, a[-0] | 0, a[NaN as any] | 0);
  return r.join(",");
}
console.log("Float64Array", bitsFloat64());

function bitsBigInt64(): string {
  const a = new BigInt64Array(4);
  a[0] = 1n; a[1] = -1n; a[2] = 9223372036854775807n; a[3] = -9223372036854775808n;
  const r: string[] = [];
  for (let i = 0; i < 4; i++) r.push(String(a[i] | 0n), String(a[i] & 255n), String(a[i] >> 1n));
  try { r.push(String((a[0] as any) | 0)); } catch (e) { r.push((e as Error).name); }
  try { r.push(String((a[0] as any) >>> 0n)); } catch (e) { r.push((e as Error).name); }
  r.push(String((a[4] as any) | 0));
  return r.join(",");
}
console.log("BigInt64Array", bitsBigInt64());

// A receiver passed in from one owner birth: the site's own fact.
function rowWidths(widths: Uint8Array, styles: Uint32Array, start: number, end: number): number {
  let t = 0;
  for (let x = start; x < end; x++) {
    const w = widths[x] | 0;
    const id = styles[x] >>> 0;
    t = (t + w * 3 + (id & 7)) | 0;
  }
  return t;
}
const W = new Uint8Array(16);
const S = new Uint32Array(16);
for (let i = 0; i < 16; i++) { W[i] = i * 17; S[i] = 0xfffffff0 + i; }
console.log("row", rowWidths(W, S, 0, 16), rowWidths(W, S, 10, 20), rowWidths(W, S, -3, 2));
