// R-TA-OOB-QUIET: an owner typed array read past its end is undefined, a
// Number stored past its end is dropped (strict module: no TypeError), and
// the int chain sees ToInt32(undefined) = 0. Keys are proven integers.
const N = 8;
const u8 = new Uint8Array(N);
const i32 = new Int32Array(N);
const f64 = new Float64Array(N);
for (let i = 0; i < N; i++) { u8[i] = i * 40; i32[i] = i * -7; f64[i] = i / 4; }
let s = 0, t = 0, nan = 0, und = 0;
for (let k = 0; k < 3 * N; k++) {
  const a = u8[k];
  if (a === undefined) und++;
  s = (s + (u8[k] | 0) + (i32[k] | 0)) | 0;
  const x = f64[k] * 2;
  if (x !== x) nan++; else t += x;
  u8[k] = k + 250;   // past the end: dropped
  i32[k] = k * 3;
  f64[k] = k + 0.5;
}
console.log(s, t, nan, und);
console.log(Array.from(u8).join(","), Array.from(i32).join(","), Array.from(f64).join(","));
// keys that grow by a loop-carried step
let acc = 0;
for (let k = 0; k < 40; k += 3) acc = (acc * 31 + (i32[k] | 0) + (u8[k + 1] | 0)) | 0;
console.log(acc, u8[100], i32[1 << 20], f64[N]);
// strict store past the end inside a function that returns the stored value
function put(a: Int16Array, k: number, v: number): number { a[k] = v; return a[k] === undefined ? -1 : a[k]; }
const i16 = new Int16Array(4);
let r = 0;
for (let k = 0; k < 10; k++) r += put(i16, k, k * 1000 + 40000);
console.log(r, Array.from(i16).join(","));
