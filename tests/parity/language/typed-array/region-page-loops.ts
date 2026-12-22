// B+ tree pages in one Uint32Array: the bisection, the shifting insert and the
// split of ordinary TypeScript, with every value a page access may meet.
const WORDS = 64;
const CAP = (WORDS - 6) / 2;
function lower(pages: Uint32Array, g: number, k: number): number {
  let lo = 0, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
function child(pages: Uint32Array, g: number, k: number): number {
  let lo = 1, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] <= k) lo = m + 1;
    else hi = m;
  }
  return lo - 1;
}
function insertAt(pages: Uint32Array, g: number, pos: number, k: number, v: number): void {
  const cnt = pages[g + 1];
  for (let j = cnt; j > pos; j--) {
    pages[g + 4 + 2 * j] = pages[g + 4 + 2 * (j - 1)];
    pages[g + 5 + 2 * j] = pages[g + 5 + 2 * (j - 1)];
  }
  pages[g + 4 + 2 * pos] = k;
  pages[g + 5 + 2 * pos] = v;
  pages[g + 1] = cnt + 1;
}
function hash(p: Uint32Array): string {
  let h = 7;
  for (let i = 0; i < p.length; i++) h = (Math.imul(h, 31) + p[i]) | 0;
  return h + "#" + p.length;
}

// A two-level tree: page 0 is the root, the leaves split at CAP pairs.
function build(pages: Uint32Array, n: number): number {
  let next = 2;
  pages[1] = 1;
  pages[5] = 1;
  pages[WORDS] = 1;
  let x = 12345;
  for (let i = 0; i < n; i++) {
    x = (Math.imul(x, 1103515245) + 12345) >>> 0;
    const at = child(pages, 0, x);
    const g = pages[5 + 2 * at] * WORDS;
    insertAt(pages, g, lower(pages, g, x), x, i);
    if (pages[g + 1] <= CAP) continue;
    const mid = pages[g + 1] >>> 1, h = next * WORDS, hc = pages[g + 1];
    for (let j = mid; j < hc; j++) {
      pages[h + 4 + 2 * (j - mid)] = pages[g + 4 + 2 * j];
      pages[h + 5 + 2 * (j - mid)] = pages[g + 5 + 2 * j];
    }
    pages[h] = 1;
    pages[h + 1] = hc - mid;
    pages[g + 1] = mid;
    insertAt(pages, 0, at + 1, pages[h + 4], next);
    next++;
  }
  return next;
}
const pages = new Uint32Array(WORDS * 40);
console.log("tree", build(pages, 400), hash(pages));
let found = 0;
for (let i = 0; i < 4000; i++) {
  const g = pages[5 + 2 * child(pages, 0, i * 1073741)] * WORDS;
  const at = lower(pages, g, i * 1073741);
  if (at < pages[g + 1]) found = (found * 33 + pages[g + 5 + 2 * at]) >>> 0;
}
console.log("found", found);

// The copy overlaps itself, runs past the page, past the array, off its front.
function page(count: number): Uint32Array {
  const p = new Uint32Array(64);
  for (let i = 0; i < 64; i++) p[i] = i * 7;
  p[1] = count;
  return p;
}
for (const [count, g, pos] of [[10, 0, 0], [10, 0, 9], [10, 0, 10], [10, 0, 12], [29, 0, 3], [30, 0, 3], [40, 0, 3],
  [10, 0, -4], [10, 0, 2.5], [10, 0, NaN], [4294967295, 0, 4294967290], [10, -0, 1], [10, 0.5, 1], [10, 1e10, 1]]) {
  const p = page(count);
  insertAt(p, g, pos, 111, 222);
  console.log("insert", count, g, pos, hash(p));
}
for (const k of [0, 28, 29, 1e9, -1, NaN, 0.5]) console.log("lower", k, lower(page(20), 0, k), lower(page(31), 2, k), lower(page(5), 100, k));

// Bounds that come from outside: a `lo` of -0 the loop never writes stays -0.
function search(a: Uint32Array, l: number, h: number, q: number): number {
  let lo = l, hi = h;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (a[2 * m] < q) lo = m + 1;
    else hi = m;
  }
  return lo;
}
for (const [l, h, q] of [[-0, 17, -1], [-0, 17, 40], [0, 17, -1], [-0, 0, 5], [3, -0, 5], [0.5, 0.25, 9], [NaN, 5, 5], [2, 200, 1e9], [2147483647, 9, 1]])
  console.log("search", l, h, q, Object.is(search(page(9), l, h, q), -0) ? "-0" : search(page(9), l, h, q));

// Receivers the declared type does not describe, and buffers that move.
const odd: any[] = [Array.from(page(6)), new Float64Array(page(6)), new Uint8Array(64).fill(3), new Uint32Array(0)];
for (const p of odd) {
  insertAt(p, 0, 1, 1.5, 2);
  console.log("other", lower(p, 0, 9), p.length, p[1], p[6]);
}
for (const p of [null, undefined]) {
  try {
    console.log(lower(p as any, 0, 9));
  } catch (e) {
    console.log("no receiver", e instanceof TypeError);
  }
}
const gone = page(9);
structuredClone(gone.buffer, { transfer: [gone.buffer] });
insertAt(gone, 0, 1, 5, 6);
console.log("detached", lower(gone, 0, 9), gone.length);
const ab = new ArrayBuffer(256, { maxByteLength: 512 });
const w = new Uint32Array(ab);
w.set(page(20));
ab.resize(64);
insertAt(w, 0, 2, 5, 6);
console.log("shrunk", lower(w, 0, 40), hash(w));

// The only calls of the bisection are in its miss path. Recursion through
// them still ends in a RangeError.
let depth = 0;
const deep: any[] = [0, 4, 0, 0];
const again = {
  valueOf(): number {
    depth++;
    return lower(deep as any, 0, 3);
  },
};
for (let i = 4; i < 16; i++) deep[i] = again;
try {
  lower(deep as any, 0, 3);
  console.log("ended");
} catch (e) {
  console.log("deep", e instanceof RangeError, depth > 100);
}
// A bounded one gives its result.
let left = 50;
const bounded: any[] = [0, 4, 0, 0];
const step = { valueOf: (): number => (left-- > 0 ? lower(bounded as any, 0, 2) : 1) };
for (let i = 4; i < 16; i++) bounded[i] = step;
console.log("bounded", lower(bounded as any, 0, 2), left);
