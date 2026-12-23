// misses through a shrunk length-tracking view, a detached buffer, a property named "undefined",
// a sum that passes 2^53, Uint32 extremes.
function rel(a: Uint16Array, i: number, j: number): string {
  const x = a[i];
  const y = a[j];
  const s = x + y;
  return (x < y) + "," + (x >= y) + "," + (s | 0) + "," + (x || 3) + "," + (x && 4) + "," + x + "," + s + "," + (~x) + "," + (y >>> 1);
}
function chain(t: Uint8Array, d: Uint16Array, i: number): string {
  // the key of the outer read may be undefined: property "undefined"
  const c = t[d[i]];
  const e = c + 1;
  return c + "," + e + "," + (c < 5) + "," + (c | 0);
}
function big(a: Uint32Array, i: number): string {
  const x = a[i];
  const m1 = x * 1048576;
  const m2 = m1 * 1048576;
  const m3 = m2 * 1048576 + x;
  const top = x + x + x + x;
  return m1 + "," + m2 + "," + m3 + "," + (m3 > m2) + "," + (top >= 17179869180) + "," + (x >>> 0) + "," + (x | 0) + "," + (x >> 31) + "," + (x < 2147483648) + "," + (x + 1);
}
function count(a: Int32Array, lo: number, n: Int32Array, k: number): number {
  let sum = 0;
  let guard = 0;
  for (let m = a[lo]; m < n[k]; m++) {
    sum = (sum + (a[m] | 0)) | 0;
    if (++guard > 50) break;
  }
  return sum;
}
const buf = new ArrayBuffer(16, { maxByteLength: 32 });
const tracking = new Uint16Array(buf);
for (let i = 0; i < 8; i++) tracking[i] = i * 1000 + 1;
console.log(rel(tracking, 1, 6));
buf.resize(4);
console.log(rel(tracking, 1, 6));
console.log(rel(tracking, 6, 1));
console.log(rel(tracking, 5, 6));
buf.resize(32);
console.log(rel(tracking, 1, 6));
const fixed = new Uint16Array(8);
fixed[1] = 9;
fixed[6] = 70;
console.log(rel(fixed, 1, 6));
const moved = fixed.buffer.transfer();
console.log(rel(fixed, 1, 6), moved.byteLength);

const t = new Uint8Array([1, 2, 3, 4]);
const d = new Uint16Array([3, 0, 9]);
console.log(chain(t, d, 0), chain(t, d, 2), chain(t, d, 5));
(Uint8Array.prototype as any)["undefined"] = 41;
console.log(chain(t, d, 0), chain(t, d, 2), chain(t, d, 5));
(t as any)["undefined"] = "own";
console.log(chain(t, d, 0), chain(t, d, 2), chain(t, d, 5));
delete (Uint8Array.prototype as any)["undefined"];

const u = new Uint32Array([4294967295, 2147483648, 0, 1]);
for (let i = 0; i < 6; i++) console.log(big(u, i));
const a32 = new Int32Array([1, 2, 3, 4, 5, 6, -7, 8]);
const n32 = new Int32Array([8, 3, -1, 100]);
for (let lo = 0; lo < 10; lo++) {
  let line = "";
  for (let k = 0; k < 5; k++) line += count(a32, lo, n32, k) + " ";
  console.log(line);
}
