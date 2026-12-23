// Element keys that are the loop's counter or computed from it, where the
// counter starts, steps or stops at a value no integer holds (-0, a fraction,
// NaN) or no int32 (2^31, 2^32, 2^53). -0 names element 0; every other such
// key names nothing. The counter and the key are used as Numbers as well: a
// -0 kept as an integer shows in `1 / i`, `Object.is` and a float store.

const f64 = new Float64Array([1, 2, 3, 4]);
const u32 = new Uint32Array([1, 2, 3, 4]);

function show(v: unknown): string {
  return Object.is(v, -0) ? "-0" : String(v);
}
function read(start: number, n: number, step: number): string {
  let s = 0, inverse = 0, zeros = 0, turns = 0;
  for (let i = start; i < n; i += step) {
    if (++turns > 6) break;
    s = s + (f64[i] ?? 10);
    inverse = inverse + 1 / i;
    if (Object.is(i, -0)) zeros++;
  }
  return [s, inverse, zeros, turns].map(show).join();
}
function sum(n: number): number {
  let s = 0;
  for (let i = -0; i < n; i++) s = s + f64[i];
  return s;
}
function sumAndInverse(n: number): number {
  let s = 0;
  for (let i = -0; i < n; i++) s = s + 1 / i + u32[i];
  return s;
}
function negated(a: Uint32Array, n: number): string {
  const keys = new Float64Array(6);
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = -i;
    s = s + (a[k] === undefined ? 100 : a[k]);
    keys[i] = k;
  }
  return show(s) + "|" + Array.from(keys, show).join();
}
function product(a: Uint32Array, by: number, n: number): string {
  const seen: string[] = [];
  for (let i = 0; i < n; i++) {
    const k = i * by;
    seen.push(show(k) + "=" + a[k]);
  }
  return seen.join();
}
function elementTimes(a: Uint32Array, by: number): string {
  const zero = new Uint32Array(2);
  const k = zero[0] * by;
  const missed = zero[9] * by;
  return [k, 1 / k, a[k], missed, a[missed]].map(show).join();
}
function stores(start: number, n: number): string {
  const out = new Float64Array(4);
  let turns = 0;
  for (let i = start; i < n; i++) {
    if (++turns > 6) break;
    out[i] = i;
    out[3] = 1 / i;
  }
  return Array.from(out, show).join();
}
function down(from: number): string {
  let s = "";
  for (let i = from; i > -3; i--) s += show(i) + ":" + f64[i] + ":" + f64[i * -1] + " ";
  return s;
}
function names(start: number, n: number): string {
  let s = "";
  for (let i = start; i < n; i++) s += `${i}=${u32[i]};`;
  return s;
}

const starts = [0, -0, 0.5, -0.5, -2, NaN, 2147483647, 4294967295, 9007199254740991, -Infinity];
for (const start of starts) {
  console.log(show(start), read(start, 5, 1), read(start, 5, 0.5), read(start, start + 4, 2));
  console.log(show(start), stores(start, 4), stores(start, start + 3));
}
for (const n of [0, 1, 2, 4, 5, 1.5]) console.log(n, sum(n), sumAndInverse(n), negated(u32, n));
for (const by of [1, -1, 0, -0, 0.5, 2147483648, 4294967296, 9007199254740992, 1e300, Infinity]) {
  console.log(show(by), product(u32, by, 4), elementTimes(u32, by));
}
for (const from of [2, 0, -0, 3.5, 5]) console.log(show(from), down(from));
console.log(names(-0, 3), names(-1, 2), names(0.5, 3), names(4294967294, 4294967297));
