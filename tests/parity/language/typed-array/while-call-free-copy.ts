// R-LOOP-NOPOLL-WHILE / R-LOOP-BISECT / R-LOOP-NOPOLL-STRIDE / R-TA-INT-CMP-BRANCH:
// `while` loops run in a call-free copy (no back-edge poll) that leaves for the
// ordinary loop at any call; a bisection is bounded by an entry test, any other
// while loop by a strided look at the collector; an `if` over a typed-array
// element compare branches from both of its arms. Every case here must keep
// exact semantics: out-of-bounds, fractional and negative keys, NaN, -0,
// receivers that are not typed arrays, detached and view receivers, entry
// values outside the bisection's range, and leaving the copy mid-loop.
function bisect32(u: Uint32Array, lo: number, hi: number, key: number): number {
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
function bisectI32(u: Int32Array, key: number): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (key <= u[m]) hi = m; else lo = m + 1; }
  return lo;
}
function bisectF64(u: Float64Array, key: number): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
function bisectArr(u: any[], key: any): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
function bisectAny(u: any, lo: any, hi: any, key: any): any {
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
function scan(u: Uint32Array, key: number): number {
  let i = 0;
  while (i < u.length && u[i] !== key) i++;
  return i;
}
function scanBreak(u: Int16Array, key: number): number {
  let i = 0;
  while (i < 1000000) { if (u[i] === key) break; i = i + 1; }
  return i;
}
function scanReturn(u: Int8Array, key: number): string {
  let i = 0;
  while (i < u.length) { if (u[i] < key) return "at " + i; i = i + 1; }
  return "none " + i;
}
// Two bindings, one written per iteration: leaving the copy mid-loop must hand
// the ordinary loop both values as they are.
function walk2(arr: any[]): number {
  let x = 0, y = 0.5;
  while (x + y < 40) {
    if (arr[Math.floor(x + y)] < 5) x = x + 1; else y = y + 1.5;
  }
  return x * 1000 + y;
}
function cmpOps(u: Uint32Array, v: Int8Array, i: number, k: number): string {
  let out = "";
  if (u[i] < k) out += "a"; else out += "A";
  if (u[i] <= k) out += "b"; else out += "B";
  if (u[i] > k) out += "c"; else out += "C";
  if (u[i] >= k) out += "d"; else out += "D";
  if (u[i] === k) out += "e"; else out += "E";
  if (u[i] !== k) out += "f"; else out += "F";
  if (v[i] < k) out += "g"; else out += "G";
  if (v[i] == k) out += "h"; else out += "H";
  if (v[i] != k) out += "i"; else out += "I";
  return out;
}
function show(label: string, f: () => unknown): void {
  try { console.log(label, String(f())); } catch (e) { console.log(label, "threw", (e as Error).name); }
}

// The first loop of the program to look at the collector: the poll word starts
// armed, so the strided copy leaves for the ordinary loop at its first look.
show("first look leaves the copy", () => scan(new Uint32Array(200000), 1));

const N = 4096;
const u = new Uint32Array(N);
for (let i = 0; i < N; i++) u[i] = i * 3;
const s = new Int32Array(N);
for (let i = 0; i < N; i++) s[i] = (i - 2048) * 5;
const f = new Float64Array(N);
for (let i = 0; i < N; i++) f[i] = i * 0.5 - 100;
f[17] = NaN;
const arr: number[] = [];
for (let i = 0; i < N; i++) arr.push(i * 3);

for (const k of [-1, 0, 1, 2, 3, 3000, 12285, 12286, 99999, 2.5, NaN, -0]) {
  show(`bisect32 ${k}`, () => bisect32(u, 0, N, k));
  show(`bisectI32 ${k}`, () => bisectI32(s, k));
  show(`bisectF64 ${k}`, () => bisectF64(f, k));
  show(`bisectArr ${k}`, () => bisectArr(arr, k));
}
// Entry values outside the bisection's range run the ordinary loop.
show("lo negative", () => bisect32(u, -5, 10, 7));
show("hi past 2^31", () => bisect32(u, 0, 2 ** 31 + 6, 7));
show("hi past length", () => bisect32(u, 4000, 5000, 99999));
show("lo fractional", () => bisect32(u, 0.5, 9, 7));
show("hi NaN", () => bisect32(u, 0, NaN, 7));
show("lo -0", () => Object.is(bisect32(u, -0, 0, 7), -0));
show("lo -0 run", () => bisect32(u, -0, 9, 7));
show("hi 2^32 - 2", () => bisectAny(u, 0, 2 ** 32 - 2, 7));
show("lo string", () => bisectAny(u, "0", 9, 7));
show("receiver plain object", () => bisectAny({ 0: 1, 1: 5, 2: 9, 3: 13 }, 0, 4, 6));
show("receiver string", () => bisectAny("abcdef", 0, 6, "d"));
show("receiver null", () => bisectAny(null, 0, 4, 6));
show("receiver view", () => bisect32(new Uint32Array(u.buffer, 64, 100), 0, 100, 200));
show("receiver Uint8Array as Uint32Array", () => bisectAny(new Uint8Array([1, 2, 3, 250]), 0, 4, 3));
const mixed: any[] = [1, 2, 3, 4, 5, 6, 7, 8, "x", 10, 11, 12];
show("mixed array", () => bisectArr(mixed, 9));
show("mixed key", () => bisectArr(arr, "300"));
const big = new Uint32Array(8);
for (let i = 0; i < 8; i++) big[i] = 0x80000000 + i;
show("bisect high bit", () => bisect32(big, 0, 8, 0x80000004));
show("bisect high bit negative key", () => bisect32(big, 0, 8, -1));

const detachable = new Uint32Array(new ArrayBuffer(64));
for (let i = 0; i < 16; i++) detachable[i] = i;
show("before detach", () => bisect32(detachable, 0, 16, 9));
show("detach", () => (detachable.buffer as any).transfer().byteLength);
show("after detach", () => bisect32(detachable, 0, 16, 9));

// Strided copies: past the stride, and with allocation just before.
const long = new Uint32Array(200000);
for (let i = 0; i < long.length; i++) long[i] = i;
show("scan long", () => scan(long, 199999));
show("scan missing", () => scan(long, 7777777));
let junk: any[] = [];
for (let i = 0; i < 300000; i++) junk.push({ i, s: "x" + i });
show("scan after alloc", () => scan(long, 150000));
junk = [];
const sh = new Int16Array(70000);
sh[69999] = -3;
show("scanBreak", () => scanBreak(sh, -3));
show("scanBreak oob", () => scanBreak(new Int16Array(4), 1));
show("scanReturn", () => scanReturn(new Int8Array([5, 6, -7, 8]), 0));
show("scanReturn none", () => scanReturn(new Int8Array([5, 6, 7, 8]), 0));

const w: any[] = [];
for (let i = 0; i < 60; i++) w.push(i % 7);
show("walk2", () => walk2(w));
w[12] = "str";
show("walk2 leaves mid-loop", () => walk2(w));
w[3] = { valueOf() { return 1; } };
show("walk2 valueOf", () => walk2(w));

const v = new Int8Array([-128, -1, 0, 1, 127]);
const uu = new Uint32Array([0, 1, 0xffffffff, 7, 0x80000000]);
for (const i of [0, 1, 2, 3, 4, 5, -1, 1.5, NaN, -0, 2 ** 32]) {
  for (const k of [-1, 0, 1, 7, 0xffffffff, -0, NaN]) {
    show(`cmp ${i} ${k}`, () => cmpOps(uu, v, i, k));
  }
}
