// A walk over pages of one typed array: page numbers, offsets and search
// bounds that are integers, or `undefined` where a read names no element.
const out: string[] = [];
const show = (name: string, f: () => unknown) => {
  try { out.push(name + " " + String(f())); } catch (e) { out.push(name + " " + (e as Error).name); }
};
const W = 16;

// Every page number a caller passes is an element of an array, or a miss.
function find(pages: Uint32Array, root: number, k: number, max: number): string {
  let p = root, path = "";
  for (let d = 0; d < max; d++) {
    const g = p * W;
    path += p + "@" + g + " ";
    if (pages[g] === 1) return path + "leaf";
    let lo = 1, hi = pages[g + 1];
    while (lo < hi) {
      const m = (lo + hi) >>> 1;
      if (pages[g + 2 + 2 * m] <= k) lo = m + 1;
      else hi = m;
    }
    path += lo + "/" + hi + " ";
    p = pages[g + 3 + 2 * (lo - 1)];
  }
  return path + "end " + p;
}
function tree(): Uint32Array {
  const t = new Uint32Array(W * 5);
  t[1] = 3; t[3] = 1; t[4] = 10; t[5] = 2; t[6] = 20; t[7] = 3;
  t[W] = t[2 * W] = 1;
  t[3 * W + 1] = 2; t[3 * W + 3] = 4000000000; t[3 * W + 4] = 25; t[3 * W + 5] = 4;
  t[4 * W + 1] = 2147483647; t[4 * W + 3] = 1; t[4 * W + 4] = 7;
  return t;
}
const t = tree(), st = new Uint32Array(3);
st[1] = 3; st[2] = 4294967295;
for (const k of [0, 10, 15, 20, 24, 25, 4294967295]) show("k" + k, () => find(t, st[0], k, 6));
show("root 3", () => find(t, st[1], 30, 4));
show("root far", () => find(t, st[2], 1, 4));
show("root missing", () => find(t, st[9], 1, 3));

// The same with values of another kind: each has its own callers.
function findAny(pages: Uint32Array, root: any, k: number): string {
  let p = root, path = "";
  for (let d = 0; d < 3; d++) {
    const g = p * W;
    path += String(p) + "@" + String(g) + " ";
    let lo = 1, hi = pages[g + 1];
    while (lo < hi) { const m = (lo + hi) >>> 1; if (pages[g + 2 + 2 * m] <= k) lo = m + 1; else hi = m; }
    p = pages[g + 3 + 2 * (lo - 1)];
  }
  return path + p;
}
for (const r of [0.0625, -0.0625, -1, -0, NaN, Infinity, 2 ** 53, "0", "", null, undefined, true, 1n, {}] as any[])
  show("any " + typeof r + " " + String(r), () => findAny(t, r, 12));
function findHalf(pages: Uint32Array, root: number): string {
  let p = root;
  const g = p * W, n = pages[g + 1];
  return p + " " + g + " " + n + " " + (1 / p) + " " + Object.is(p, -0);
}
show("half", () => findHalf(t, st[1] / 2));
show("minus zero", () => findHalf(t, -st[0]));

// A parameter the body writes, before and after the copy.
function stepped(pages: Uint32Array, root: number): string {
  root = pages[root * W + 3];
  let p = root;
  root = 7;
  p = pages[p * W + 4];
  return p + " " + root;
}
show("stepped", () => stepped(t, st[0]) + " " + stepped(t, st[1]) + " " + stepped(t, st[8]));

// The bound of a search leaves the loop as itself: read, compared, returned.
function bound(a: Uint16Array, g: number, k: number): string {
  let lo = 0, hi = a[g];
  while (lo < hi) { const m = (lo + hi) >>> 1; if (a[m] < k) lo = m + 1; else hi = m; }
  const same = hi === lo, was = hi;
  hi = a[g + lo];
  return lo + " " + was + " " + same + " " + typeof hi + " " + (hi + 1) + " " + (hi | 0) + " " + (hi || "none");
}
const u = new Uint16Array([0, 1, 3, 5, 65535, 9]);
for (const g of [0, 1, 2, 3, 5, 6, -1, 0.5]) show("bound " + g, () => bound(u, g, 3));

// Signed elements, products past 2^32 and offsets below 0.
function signed(a: Int32Array, i: number): string {
  let p = a[i];
  const far = p * 1048576, back = far + 3 - a[i + 1];
  if (back > 0) p = a[i + 2];
  return p + " " + far + " " + back + " " + a[back] + " " + a[p - 1];
}
const s = new Int32Array([-1, 2147483647, 5, -2147483648, 0, 3, 1]);
for (let i = 0; i < 8; i++) show("signed " + i, () => signed(s, i));

// The array changes between two pages.
function detachWalk(pages: Uint32Array, root: number, at: number): string {
  let p = root, path = "";
  for (let d = 0; d < 4; d++) {
    if (d === at) structuredClone(pages.buffer, { transfer: [pages.buffer as ArrayBuffer] });
    const g = p * W;
    let lo = 1, hi = pages[g + 1];
    while (lo < hi) { const m = (lo + hi) >>> 1; if (pages[g + 2 + 2 * m] <= 12) lo = m + 1; else hi = m; }
    p = pages[g + 3 + 2 * (lo - 1)];
    path += p + "/" + hi + " ";
  }
  return path;
}
for (let at = 0; at < 5; at++) show("detach " + at, () => detachWalk(tree(), st[0], at));
console.log(out.join("\n"));
