// A typed-array read whose key is itself an element read: past the end of the key array the key is `undefined`,
// the property name "undefined", which nothing here defines, so the read is `undefined` (ECMA-262 7.1.19, 10.4.5.4).
// A Number key that names no element (negative, past the length, NaN) is `undefined` without any property lookup.

const tInt8 = new Int8Array([0, 5, 250, 3, 100, 0, 9, 77]);
const sInt8 = new Int8Array([1, 0, 7, 9, 200, 5, 2, 120]);
const bInt8 = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vInt8 = tInt8.subarray(2, 7);
function ownInt8(i: number): string {
  const x = (tInt8[sInt8[i]] || 12) + sInt8[0];
  const y = tInt8[sInt8[i]];
  const k = sInt8[i];
  const z = tInt8[k];
  const w = (tInt8[sInt8[i]] + sInt8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteInt8(i: number): string {
  const x = (tInt8[bInt8[i]] || 12) + bInt8[0];
  const y = tInt8[bInt8[i]];
  const k = bInt8[i];
  const z = tInt8[k];
  const w = (tInt8[bInt8[i]] + bInt8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewInt8(i: number): string {
  const x = (vInt8[bInt8[i]] || 12) + bInt8[0];
  const y = vInt8[bInt8[i]];
  const k = bInt8[i];
  const z = vInt8[k];
  const w = (vInt8[bInt8[i]] + bInt8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanInt8(i: number): string {
  const y = tInt8[bInt8[i] + 1];
  const x = (tInt8[bInt8[i] + 1] || 12) + bInt8[0];
  return x + "|" + y + "|" + typeof y;
}
function parInt8(t: Int8Array, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulInt8(t: Int8Array | null, i: number): string {
  try {
    const y = t![bInt8[i]];
    return String((t![bInt8[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Int8", i, ownInt8(i), byteInt8(i), viewInt8(i), nanInt8(i), parInt8(tInt8, bInt8, i), nulInt8(i === 3 ? null : tInt8, i));
}
const tUint8 = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
const sUint8 = new Uint8Array([1, 0, 7, 9, 200, 5, 2, 120]);
const bUint8 = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vUint8 = tUint8.subarray(2, 7);
function ownUint8(i: number): string {
  const x = (tUint8[sUint8[i]] || 12) + sUint8[0];
  const y = tUint8[sUint8[i]];
  const k = sUint8[i];
  const z = tUint8[k];
  const w = (tUint8[sUint8[i]] + sUint8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteUint8(i: number): string {
  const x = (tUint8[bUint8[i]] || 12) + bUint8[0];
  const y = tUint8[bUint8[i]];
  const k = bUint8[i];
  const z = tUint8[k];
  const w = (tUint8[bUint8[i]] + bUint8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewUint8(i: number): string {
  const x = (vUint8[bUint8[i]] || 12) + bUint8[0];
  const y = vUint8[bUint8[i]];
  const k = bUint8[i];
  const z = vUint8[k];
  const w = (vUint8[bUint8[i]] + bUint8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanUint8(i: number): string {
  const y = tUint8[bUint8[i] + 1];
  const x = (tUint8[bUint8[i] + 1] || 12) + bUint8[0];
  return x + "|" + y + "|" + typeof y;
}
function parUint8(t: Uint8Array, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulUint8(t: Uint8Array | null, i: number): string {
  try {
    const y = t![bUint8[i]];
    return String((t![bUint8[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Uint8", i, ownUint8(i), byteUint8(i), viewUint8(i), nanUint8(i), parUint8(tUint8, bUint8, i), nulUint8(i === 3 ? null : tUint8, i));
}
const tUint8Clamped = new Uint8ClampedArray([0, 5, 250, 3, 100, 0, 9, 77]);
const sUint8Clamped = new Uint8ClampedArray([1, 0, 7, 9, 200, 5, 2, 120]);
const bUint8Clamped = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vUint8Clamped = tUint8Clamped.subarray(2, 7);
function ownUint8Clamped(i: number): string {
  const x = (tUint8Clamped[sUint8Clamped[i]] || 12) + sUint8Clamped[0];
  const y = tUint8Clamped[sUint8Clamped[i]];
  const k = sUint8Clamped[i];
  const z = tUint8Clamped[k];
  const w = (tUint8Clamped[sUint8Clamped[i]] + sUint8Clamped[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteUint8Clamped(i: number): string {
  const x = (tUint8Clamped[bUint8Clamped[i]] || 12) + bUint8Clamped[0];
  const y = tUint8Clamped[bUint8Clamped[i]];
  const k = bUint8Clamped[i];
  const z = tUint8Clamped[k];
  const w = (tUint8Clamped[bUint8Clamped[i]] + bUint8Clamped[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewUint8Clamped(i: number): string {
  const x = (vUint8Clamped[bUint8Clamped[i]] || 12) + bUint8Clamped[0];
  const y = vUint8Clamped[bUint8Clamped[i]];
  const k = bUint8Clamped[i];
  const z = vUint8Clamped[k];
  const w = (vUint8Clamped[bUint8Clamped[i]] + bUint8Clamped[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanUint8Clamped(i: number): string {
  const y = tUint8Clamped[bUint8Clamped[i] + 1];
  const x = (tUint8Clamped[bUint8Clamped[i] + 1] || 12) + bUint8Clamped[0];
  return x + "|" + y + "|" + typeof y;
}
function parUint8Clamped(t: Uint8ClampedArray, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulUint8Clamped(t: Uint8ClampedArray | null, i: number): string {
  try {
    const y = t![bUint8Clamped[i]];
    return String((t![bUint8Clamped[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Uint8Clamped", i, ownUint8Clamped(i), byteUint8Clamped(i), viewUint8Clamped(i), nanUint8Clamped(i), parUint8Clamped(tUint8Clamped, bUint8Clamped, i), nulUint8Clamped(i === 3 ? null : tUint8Clamped, i));
}
const tInt16 = new Int16Array([0, 5, 250, 3, 100, 0, 9, 77]);
const sInt16 = new Int16Array([1, 0, 7, 9, 200, 5, 2, 120]);
const bInt16 = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vInt16 = tInt16.subarray(2, 7);
function ownInt16(i: number): string {
  const x = (tInt16[sInt16[i]] || 12) + sInt16[0];
  const y = tInt16[sInt16[i]];
  const k = sInt16[i];
  const z = tInt16[k];
  const w = (tInt16[sInt16[i]] + sInt16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteInt16(i: number): string {
  const x = (tInt16[bInt16[i]] || 12) + bInt16[0];
  const y = tInt16[bInt16[i]];
  const k = bInt16[i];
  const z = tInt16[k];
  const w = (tInt16[bInt16[i]] + bInt16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewInt16(i: number): string {
  const x = (vInt16[bInt16[i]] || 12) + bInt16[0];
  const y = vInt16[bInt16[i]];
  const k = bInt16[i];
  const z = vInt16[k];
  const w = (vInt16[bInt16[i]] + bInt16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanInt16(i: number): string {
  const y = tInt16[bInt16[i] + 1];
  const x = (tInt16[bInt16[i] + 1] || 12) + bInt16[0];
  return x + "|" + y + "|" + typeof y;
}
function parInt16(t: Int16Array, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulInt16(t: Int16Array | null, i: number): string {
  try {
    const y = t![bInt16[i]];
    return String((t![bInt16[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Int16", i, ownInt16(i), byteInt16(i), viewInt16(i), nanInt16(i), parInt16(tInt16, bInt16, i), nulInt16(i === 3 ? null : tInt16, i));
}
const tUint16 = new Uint16Array([0, 5, 250, 3, 100, 0, 9, 77]);
const sUint16 = new Uint16Array([1, 0, 7, 9, 200, 5, 2, 120]);
const bUint16 = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vUint16 = tUint16.subarray(2, 7);
function ownUint16(i: number): string {
  const x = (tUint16[sUint16[i]] || 12) + sUint16[0];
  const y = tUint16[sUint16[i]];
  const k = sUint16[i];
  const z = tUint16[k];
  const w = (tUint16[sUint16[i]] + sUint16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteUint16(i: number): string {
  const x = (tUint16[bUint16[i]] || 12) + bUint16[0];
  const y = tUint16[bUint16[i]];
  const k = bUint16[i];
  const z = tUint16[k];
  const w = (tUint16[bUint16[i]] + bUint16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewUint16(i: number): string {
  const x = (vUint16[bUint16[i]] || 12) + bUint16[0];
  const y = vUint16[bUint16[i]];
  const k = bUint16[i];
  const z = vUint16[k];
  const w = (vUint16[bUint16[i]] + bUint16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanUint16(i: number): string {
  const y = tUint16[bUint16[i] + 1];
  const x = (tUint16[bUint16[i] + 1] || 12) + bUint16[0];
  return x + "|" + y + "|" + typeof y;
}
function parUint16(t: Uint16Array, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulUint16(t: Uint16Array | null, i: number): string {
  try {
    const y = t![bUint16[i]];
    return String((t![bUint16[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Uint16", i, ownUint16(i), byteUint16(i), viewUint16(i), nanUint16(i), parUint16(tUint16, bUint16, i), nulUint16(i === 3 ? null : tUint16, i));
}
const tInt32 = new Int32Array([0, 5, 250, 3, 100, 0, 9, 77]);
const sInt32 = new Int32Array([1, 0, 7, 9, 200, 5, 2, 120]);
const bInt32 = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vInt32 = tInt32.subarray(2, 7);
function ownInt32(i: number): string {
  const x = (tInt32[sInt32[i]] || 12) + sInt32[0];
  const y = tInt32[sInt32[i]];
  const k = sInt32[i];
  const z = tInt32[k];
  const w = (tInt32[sInt32[i]] + sInt32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteInt32(i: number): string {
  const x = (tInt32[bInt32[i]] || 12) + bInt32[0];
  const y = tInt32[bInt32[i]];
  const k = bInt32[i];
  const z = tInt32[k];
  const w = (tInt32[bInt32[i]] + bInt32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewInt32(i: number): string {
  const x = (vInt32[bInt32[i]] || 12) + bInt32[0];
  const y = vInt32[bInt32[i]];
  const k = bInt32[i];
  const z = vInt32[k];
  const w = (vInt32[bInt32[i]] + bInt32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanInt32(i: number): string {
  const y = tInt32[bInt32[i] + 1];
  const x = (tInt32[bInt32[i] + 1] || 12) + bInt32[0];
  return x + "|" + y + "|" + typeof y;
}
function parInt32(t: Int32Array, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulInt32(t: Int32Array | null, i: number): string {
  try {
    const y = t![bInt32[i]];
    return String((t![bInt32[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Int32", i, ownInt32(i), byteInt32(i), viewInt32(i), nanInt32(i), parInt32(tInt32, bInt32, i), nulInt32(i === 3 ? null : tInt32, i));
}
const tUint32 = new Uint32Array([0, 5, 250, 3, 100, 0, 9, 77]);
const sUint32 = new Uint32Array([1, 0, 7, 9, 200, 5, 2, 120]);
const bUint32 = new Uint8Array([3, 0, 7, 8, 255, 5]);
const vUint32 = tUint32.subarray(2, 7);
function ownUint32(i: number): string {
  const x = (tUint32[sUint32[i]] || 12) + sUint32[0];
  const y = tUint32[sUint32[i]];
  const k = sUint32[i];
  const z = tUint32[k];
  const w = (tUint32[sUint32[i]] + sUint32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function byteUint32(i: number): string {
  const x = (tUint32[bUint32[i]] || 12) + bUint32[0];
  const y = tUint32[bUint32[i]];
  const k = bUint32[i];
  const z = tUint32[k];
  const w = (tUint32[bUint32[i]] + bUint32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function viewUint32(i: number): string {
  const x = (vUint32[bUint32[i]] || 12) + bUint32[0];
  const y = vUint32[bUint32[i]];
  const k = bUint32[i];
  const z = vUint32[k];
  const w = (vUint32[bUint32[i]] + bUint32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nanUint32(i: number): string {
  const y = tUint32[bUint32[i] + 1];
  const x = (tUint32[bUint32[i] + 1] || 12) + bUint32[0];
  return x + "|" + y + "|" + typeof y;
}
function parUint32(t: Uint32Array, s: Uint8Array, i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  const w = (t[s[i]] + s[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function nulUint32(t: Uint32Array | null, i: number): string {
  try {
    const y = t![bUint32[i]];
    return String((t![bUint32[i]] || 12) + 1) + "|" + y;
  } catch (e: any) {
    return e.constructor.name;
  }
}
for (const i of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 40, -1, 1.5, NaN]) {
  console.log("Uint32", i, ownUint32(i), byteUint32(i), viewUint32(i), nanUint32(i), parUint32(tUint32, bUint32, i), nulUint32(i === 3 ? null : tUint32, i));
}

// A receiver whose length covers every Number the key can be: the bounds test still decides the missed key.
const full = new Uint16Array(256);
for (let i = 0; i < 256; i++) full[i] = i * 3 + 1;
const fkey = new Uint8Array([0, 255, 17]);
function fullRead(i: number): string {
  const y = full[fkey[i]];
  const x = (full[fkey[i]] || 12) + fkey[0];
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined);
}
const none = new Int32Array(0);
function noneRead(i: number): string {
  const y = none[fkey[i]];
  const x = (none[fkey[i]] || 12) + fkey[0];
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined);
}
for (const i of [0, 1, 2, 3, 4, 300, -1]) console.log("full", i, fullRead(i), noneRead(i));
function fullLoop(n: number): string {
  let hits = 0;
  let misses = 0;
  for (let i = 0; i < n; i++) {
    const y = full[fkey[i]];
    if (y === undefined) misses++;
    else hits = hits + y;
  }
  return hits + "/" + misses;
}
console.log("fullLoop", fullLoop(0), fullLoop(3), fullLoop(9));

// The cost line: a table read keyed by a symbol read, a default for a zero cost, an extra-bits read, a carried sum.
const cost = new Uint16Array(286);
for (let i = 0; i < 286; i++) cost[i] = i % 7 === 0 ? 0 : (i * 37) % 4096;
const data = new Uint8Array(40);
for (let i = 0; i < 40; i++) data[i] = (i * 53 + 7) & 255;
const extra = new Uint8Array(40);
for (let i = 0; i < 40; i++) extra[i] = i % 6;
function price(c: Uint16Array, d: Uint8Array, e: Uint8Array, lim: number): string {
  let sum = 0;
  let last = 0;
  let nans = 0;
  for (let n = 0; n < lim; n++) {
    const one = (c[d[n]] || 12) + e[n];
    if (one !== one) nans++;
    else sum = sum + one;
    last = one;
  }
  return sum + "," + last + "," + nans;
}
console.log("price", price(cost, data, extra, 0), price(cost, data, extra, 40), price(cost, data, extra, 45));
console.log("price", price(cost.subarray(3), data.subarray(1, 30), extra, 33));
