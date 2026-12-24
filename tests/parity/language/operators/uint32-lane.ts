// R-U32-LANE: a local whose every value is a uint32 lives in an i32 register
// read unsigned. Each case prints a value the lane must not change.

const u = new Uint32Array(64);
const v = new Int32Array(64);
for (let i = 0; i < 64; i++) {
  u[i] = 0xffffffff - i * 0x01234567;
  v[i] = -2147483648 + i * 0x02345678;
}
const show = (x: unknown): string =>
  typeof x + ":" + (Object.is(x, -0) ? "-0" : String(x));

function sum(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + a[i & 63]) >>> 0;
  return s;
}
function sumSigned(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + a[i & 63]) | 0;
  return s;
}
function difference(a: Uint32Array, n: number): number {
  let s = 4294967295;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) >>> 0;
  return s;
}
// LLVM 22's unroller joins the partial sums of a subtraction with
// alternating signs (loops/sub-reduction-unroll-typed-arrays): this loop's
// accumulator is an integer in both lanes.
function differenceSigned(a: Uint32Array, n: number): number {
  let s = -1;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) | 0;
  return s;
}
function severalLeaves(a: Uint32Array, b: Int32Array, n: number): number {
  let s = 1;
  for (let i = 0; i < n; i++) {
    s = (s + a[i & 63] - b[(i + 1) & 63] + a[(i + 2) & 63] - i) >>> 0;
  }
  return s;
}
console.log(show(sum(u, 0)), show(sum(u, 1)), show(sum(u, 1000)));
console.log(show(sumSigned(u, 1)), show(sumSigned(u, 1000)));
console.log(show(difference(u, 1)), show(difference(u, 1000)));
console.log(show(differenceSigned(u, 64)), show(differenceSigned(u, 100)), show(differenceSigned(u, 1000)));
console.log(show(severalLeaves(u, v, 1)), show(severalLeaves(u, v, 1000)));

// Signed views of an unsigned accumulator, inside and outside the loop.
function signedViews(a: Uint32Array, n: number): string {
  let s = 0;
  let or = 0;
  let shr = 0;
  let dbl = 0;
  for (let i = 0; i < n; i++) {
    s = (s + a[i & 63]) >>> 0;
    or += s | 0;
    shr += s >> 3;
    dbl += s;
  }
  return [s, s | 0, s >> 1, s >>> 1, ~s, -s, or, shr, dbl].map(show).join(" ");
}
console.log(signedViews(u, 1), signedViews(u, 777));

// A product past 2^53 rounds before ToUint32; only Math.imul wraps.
function products(a: Uint32Array, n: number): string {
  let p = 1;
  let q = 1;
  let small = 1;
  for (let i = 0; i < n; i++) {
    p = (p * a[i & 63] + 1) >>> 0;
    q = (Math.imul(q, a[i & 63]) + 1) >>> 0;
    small = ((small & 0xffff) * 65599 + i) >>> 0;
  }
  return [p, q, small].map(show).join(" ");
}
console.log(products(u, 1), products(u, 2), products(u, 500));
function multiply(a: number, b: number): number {
  let x = 0;
  x = a >>> 0;
  let y = 0;
  y = b >>> 0;
  return (x * y) >>> 0;
}
console.log(multiply(4294967295, 4294967295), multiply(0x9e3779b9, 0xdeadbeef));

// Exact sums that leave 2^53 round in double arithmetic.
function longSum(a: Uint32Array): number {
  let s = 0;
  s = a[0] >>> 0;
  return (s * 2097152 + s * 2097152 + s + 1) >>> 0;
}
console.log(longSum(u));

// An out-of-bounds read is undefined, the sum NaN, and ToUint32(NaN) 0.
function outOfBounds(a: Uint32Array, n: number): string {
  let s = 5;
  let log = "";
  for (let i = 0; i < n; i++) {
    s = (s + a[i]) >>> 0;
    if (i > 61) log += s + ";";
  }
  let t = 9;
  t = a[n] >>> 0;
  return log + show(t) + show(a[n]) + show(a[n] + s);
}
console.log(outOfBounds(u, 66));

// Fractions, NaN, infinities, -0 and strings entering through `>>> 0`.
function enter(x: any): string {
  let s = 0;
  s = x >>> 0;
  let t = 0;
  for (let i = 0; i < 3; i++) t = (t + x) >>> 0;
  return show(s) + "," + show(t) + "," + show(s * -1) + "," + show(0 - s);
}
for (const x of [-0, 0.5, -1.5, NaN, Infinity, 2 ** 32, 2 ** 53 + 2, -(2 ** 31), "17", null, undefined, true]) {
  console.log(enter(x));
}

// Comparisons read both sides unsigned; a signed neighbour keeps its sign.
function compares(a: Uint32Array, b: Int32Array, n: number): string {
  let hi = 0;
  let lo = 4294967295;
  let mixed = 0;
  let equal = 0;
  for (let i = 0; i < n; i++) {
    const x = a[i & 63];
    const y = a[(i * 7) & 63];
    if (x > hi) hi = x;
    if (x < lo) lo = x;
    if (x > b[i & 63]) mixed++;
    if (x === y) equal++;
    if (hi >= 2147483648 && lo <= hi) mixed += 2;
  }
  return [hi, lo, mixed, equal, hi > lo, hi === lo, hi == 4294967295, lo < -1].join(" ");
}
console.log(compares(u, v, 1), compares(u, v, 200));

// Strings, ===, typeof, keys, division and modulo.
function observed(a: Uint32Array): string {
  let s = 0;
  for (let i = 0; i < 9; i++) s = (s + a[i]) >>> 0;
  let big = 0;
  big = 0xfffffffe + 1;
  const o: Record<string, number> = {};
  o[s] = 1;
  return ["v" + s, `${s}`, s === (s | 0), s === (s | 0) >>> 0, typeof s, s / 3, s % 10,
    -s % 7, s / 0, (s - s) / -1, Object.keys(o)[0], [s, big].join("/"), JSON.stringify({ s }),
    s.toString(16), Math.max(s, 1), Math.min(s, -1), Math.floor(s / 2), s ** 2].map(show).join(" ");
}
console.log(observed(u));

// Captured, reassigned to another type, and stepped past 2^32 - 1.
function captured(a: Uint32Array): string {
  let s = 0;
  const read = () => s;
  const add = (x: number) => { s = (s + x) >>> 0; };
  a.forEach(add);
  return show(read()) + show(s);
}
function retyped(a: Uint32Array, n: number): string {
  let s: any = 0;
  for (let i = 0; i < n; i++) s = (s + a[i]) >>> 0;
  const before = show(s);
  s = "x" + s;
  const text = show(s);
  s = -1.5;
  return before + text + show(s);
}
function stepped(): string {
  let s = 0;
  s = 4294967295 >>> 0;
  s++;
  let t = 0;
  t = 0 >>> 0;
  t--;
  return show(s) + show(t);
}
console.log(captured(u), retyped(u, 5), stepped());

// Live across await, yield, try/catch and allocation (GC safepoints).
async function awaited(a: Uint32Array): Promise<string> {
  let s = 0;
  for (let i = 0; i < 6; i++) {
    s = (s + a[i]) >>> 0;
    s = ((await Promise.resolve(s)) + 1) >>> 0;
  }
  return show(s);
}
function* yielded(a: Uint32Array): Generator<number> {
  let s = 0;
  for (let i = 0; i < 4; i++) yield (s = (s + a[i]) >>> 0);
}
async function returned(x: number): Promise<number> {
  return x >>> 0;
}
function thrown(a: Uint32Array, n: number): string {
  let s = 0;
  let caught = 0;
  for (let i = 0; i < n; i++) {
    try {
      s = (s + a[i & 63]) >>> 0;
      if (s > 0xf0000000) throw new Error("big " + s);
    } catch (e) {
      caught = (caught + (e as Error).message.length + s) >>> 0;
    } finally {
      s = (s ^ i) >>> 0;
    }
  }
  return show(s) + show(caught);
}
function allocating(a: Uint32Array, n: number): string {
  let s = 0;
  let kept: number[][] = [];
  for (let i = 0; i < n; i++) {
    s = (s + a[i & 63]) >>> 0;
    kept.push([s, i]);
    if (kept.length > 1000) kept = [];
  }
  return show(s) + show(kept.length) + show(kept[0][0]);
}
console.log(thrown(u, 100), allocating(u, 50000), [...yielded(u)].join());

// Hashes and a search with uint32 state.
function adler(a: Uint32Array, n: number): number {
  let x = 1;
  let y = 0;
  for (let i = 0; i < n; i++) {
    x = (x + (a[i & 63] & 255)) % 65521;
    y = (y + x) % 65521;
  }
  return ((y << 16) | x) >>> 0;
}
function xorshift(seed: number, n: number): number {
  let x = seed >>> 0;
  for (let i = 0; i < n; i++) {
    x = (x ^ (x << 13)) >>> 0;
    x = (x ^ (x >>> 17)) >>> 0;
    x = (x ^ (x << 5)) >>> 0;
  }
  return x;
}
function mean(lo: number, hi: number): number {
  let a = lo >>> 0;
  let b = hi >>> 0;
  let steps = 0;
  while (a < b && steps < 40) {
    const m = (a + b) >>> 1;
    if (m < 3000000000) a = (m + 1) >>> 0;
    else b = m;
    steps++;
  }
  return a + steps;
}
console.log(adler(u, 5000), xorshift(2463534242, 999), mean(0, 4294967295));

Promise.all([awaited(u), returned(-1), returned(4294967296.5)]).then((r) => console.log(r.join(" ")));
