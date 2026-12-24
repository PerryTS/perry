// Loops whose start, bound and offsets are elements of an array: integers, or
// `undefined` / NaN where a read names no element. The loop takes them as
// integers and still sees each miss.
const out: string[] = [];
const show = (name: string, f: () => unknown) => {
  try { out.push(name + " " + String(f())); } catch (e) { out.push(name + " " + (e as Error).name); }
};
const at = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, -1, 0.5, NaN, 2 ** 32, 2 ** 53] as number[];

// Start and bound: up, down, both inclusive forms, and what is left of them.
function up(a: Uint32Array, h: Uint32Array, i: number): string {
  let lo = h[i], hi = h[i + 1], s = 0, n = 0;
  for (let j = lo; j < hi; j++) { s += a[j]; if (++n > 40) break; }
  return [lo, hi, s, n, lo === undefined, hi === undefined].join();
}
function sum(a: Uint32Array, h: Uint32Array, i: number): string {
  const lo = h[i], hi = h[i + 1], g = h[i + 2] * 2;
  let s = 0;
  for (let j = lo; j < hi; j++) s += a[g + j];
  for (let j = lo; j <= hi && j < 99; j++) s += 1;
  return [lo, hi, g, s].join();
}
function down(a: Uint32Array, h: Uint32Array, i: number): string {
  const cnt = h[i], pos = h[i + 1], g = h[i + 2] * 4;
  for (let j = cnt; j > pos; j--) { a[g + j] = a[g + j - 1]; }
  return [cnt, pos, g, a.slice(0, 30).join("")].join(" ");
}
const base = () => Uint32Array.from({ length: 30 }, (_, i) => (i * 7) % 10);
const h = new Uint32Array([0, 5, 1, 9, 2, 0, 3, 4294967295, 0, 2147483648, 2, 30]);
// The same without a bound that takes minutes; 4294967295 is only a start.
const small = new Uint32Array([0, 5, 1, 9, 2, 0, 3, 28, 4294967295, 4, 1, 2, 30, 6, 0]);
for (const i of at) show("up " + i, () => up(base(), h, i));
for (const i of at) if (small[i + 1] !== 4294967295) show("sum " + i, () => sum(base(), small, i));
for (const i of at) if (small[i] !== 4294967295) show("down " + i, () => down(base(), small, i));

// Signed elements: a start below 0, an offset below 0 that the index lifts.
const e = new Int16Array([-3, 4, 2, -1, 6, 3, -32768, 32767, 0, -2, 5]);
function signed(a: Uint32Array, h: Int16Array, i: number): string {
  const lo = h[i], hi = h[i + 1], g = h[i + 2] * 3;
  let s = 0;
  for (let j = lo; j < hi && s < 1e6; j++) { const v = a[g + j]; s += v === undefined ? 1000 : v; }
  let t = 0;
  for (let j = 0; j < 4; j++) t += a[g + 9 + j];
  return [lo, hi, g, s, t].join();
}
for (const i of at) show("signed " + i, () => signed(base(), e, i));

// The bounds of a search, read again after it, and written before it.
function search(a: Uint32Array, h: Uint32Array, i: number, k: number): string {
  let lo = h[i], hi = h[i + 1];
  const g = h[i + 2] * 2;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (a[g + m] < k) lo = m + 1; else hi = m; }
  const before = lo + "/" + hi;
  const next = h[lo], last = a[hi + g];
  lo = h[hi]; hi = h[i + 3];
  while (lo < hi) { const m = (lo + hi) >>> 1; if (a[m] <= k) lo = m + 1; else hi = m; }
  return [before, next, last, lo, hi, lo * 2, hi | 0].join();
}
// (lo + hi) stays below 2^32: past it the search of the source never ends.
const halves = new Uint32Array([0, 5, 1, 9, 2, 0, 3, 2147483647, 0, 2147483648, 2, 30]);
const sorted = Uint32Array.from({ length: 30 }, (_, i) => i * 3);
for (const i of at) for (const k of [0, 10, 88, 1e9]) show("search " + i + " " + k, () => search(sorted, halves, i, k));

// One local that is an element first and a sum with a miss in it later.
function mixed(a: Uint32Array, h: Uint32Array, i: number): string {
  let g = h[i];
  let r = "";
  for (let round = 0; round < 3; round++) {
    let s = 0;
    for (let j = 0; j < 4; j++) s += a[g + j];
    r += g + ":" + s + " ";
    g = h[g] + h[i + round];
  }
  return r;
}
for (const i of at) show("mixed " + i, () => mixed(base(), h, i));

// A region that only needs a Number runs for NaN as well.
function scale(a: Float64Array, h: Uint32Array, i: number): string {
  const f = h[i] * 3;
  let s = 0;
  for (let j = 0; j < a.length; j++) s += a[j] * f;
  return f + " " + s;
}
const f = new Float64Array([0.5, 1.5, -2, 8]);
for (const i of at) show("scale " + i, () => scale(f, h, i));
console.log(out.join("\n"));
