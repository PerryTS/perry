// A counted loop is lowered as a call-free region with the ordinary loop as
// its miss path, and that pair twice: with and without a collection poll. A
// loop the region refuses at entry (a fractional bound or start, an index
// window past the end) runs the ordinary loop of the call-free copy, which
// must know the array's live length there: the elements of an array held by a
// module variable were read as `undefined`.

const f64 = new Float64Array([1, 2, 3, 4]);
const u32 = new Uint32Array([1, 2, 3, 4]);
const u8 = new Uint8Array([1, 2, 3, 4]);

function masked(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + u32[i & 3];
  return s;
}
function direct(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + f64[i];
  return s;
}
function from(start: number, n: number): number {
  let s = 0;
  for (let i = start; i < n; i++) s = s + u8[i & 3];
  return s;
}
function negativeZero(n: number): number {
  let s = 0;
  for (let i = -0; i < n; i++) s = s + u32[i & 3] + f64[i];
  return s;
}
function down(n: number): number {
  let s = 0;
  for (let i = n; i > 0; i--) s = s + u32[i & 3];
  return s;
}
function fill(n: number): string {
  const out = new Uint32Array(4);
  for (let i = 0; i < n; i++) out[i & 3] = i + 7;
  return out.join();
}
function copy(to: Uint32Array, n: number): string {
  for (let i = 0; i < n; i++) to[i & 3] = u32[i & 3];
  return to.join();
}
function param(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + a[i & 3]) | 0;
  return s;
}
function nested(n: number, m: number): number {
  let s = 0;
  for (let k = 0; k < m; k++) {
    for (let i = 0; i < n; i++) s = s + u32[(i + k) & 3];
  }
  return s;
}
function bisect(k: number, hi: number): number {
  let lo = 0;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (u32[m & 3] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}

function firstOf(n: number): any {
  let last: any = "none";
  for (let i = 0; i < n; i++) last = u32[i & 3];
  return last;
}
function above(n: number, k: number): number {
  let count = 0;
  for (let i = 0; i < n; i++) if (u8[i & 3] > k) count = count + 1;
  return count;
}
function int32(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + u32[i & 3]) | 0;
  return s;
}
function rebound(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + grow[i & 3];
  return s;
}
let grow = new Uint32Array(2);

const bounds = [0, 1, 1.5, 3.5, 4, 5, 9.25, -1, NaN];
for (const n of bounds) {
  console.log(n, masked(n), direct(n), negativeZero(n), down(n === n ? n : 0));
  console.log(n, fill(n), copy(new Uint32Array(4), n), param(u32, n), nested(n, 3));
  grow = new Uint32Array([n | 0, 5, 6, 7]);
  console.log(n, bisect(3, n), firstOf(n), above(n, 1), int32(n), rebound(n));
}
for (const start of [0, -0, 0.5, -2, 2, 2.5]) {
  console.log(start, from(start, 4), from(start, 4.5), from(start, 9));
}
