// A helper that loops over a typed array works the same inside its caller.
const out: string[] = [];
const show = (name: string, f: () => unknown) => {
  try { out.push(name + " " + String(f())); } catch (e) { out.push(name + " " + (e as Error).name); }
};
const W = 16;

function lower(a: Uint32Array, g: number, k: number): number {
  let lo = 0, hi = a[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (a[g + 2 + m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
function shift(a: Uint32Array, g: number, pos: number, k: number): void {
  const n = a[g + 1];
  for (let j = n; j > pos; j--) a[g + 2 + j] = a[g + 1 + j];
  a[g + 2 + pos] = k;
  a[g + 1] = n + 1;
}
// Writes its own parameters.
function countDown(a: Uint8Array, n: number): number {
  let s = 0;
  while (n > 0) { n--; s = s + a[n]; }
  return s;
}
// Copies between two arrays that may be one.
function copy(to: Uint8Array, from: Uint8Array, n: number, by: number): number {
  let i = 0;
  for (; i < n; i++) to[i + by] = from[i] + 1;
  return i;
}
// Its loop variable starts again on every call.
function runs(a: Uint8Array, from: number): number {
  let seen = 0, last = -1;
  for (let i = from; i < 8; i++) { if (a[i] !== last) seen++; last = a[i]; }
  return seen;
}
function total(a: Float64Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + a[i];
  return s;
}

function build(keys: number[]): string {
  const pages = new Uint32Array(3 * W);
  for (let i = 0; i < keys.length; i++) {
    const g = (i % 3) * W;
    if (pages[g + 1] < W - 3) shift(pages, g, lower(pages, g, keys[i]), keys[i]);
  }
  return pages.join();
}
// The call is an operand: the ones before it were evaluated first.
function find(pages: Uint32Array, p: number, k: number): string {
  let r = "";
  for (let i = 0; i < 3; i++) {
    const g = ((p + i) % 3) * W;
    r += pages[g + 2 + lower(pages, g, k)] + ":" + (g + 1 + 2 * lower(pages, g, k + i)) + ",";
  }
  return r;
}
let moved = 0;
const bump = () => { moved++; return moved; };
function order(a: Uint8Array): string {
  let x = 1;
  const y = x++ + countDown(a, 3) * x;
  const z = bump() + countDown(a, bump()) + moved;
  const w = [x, (x = 5), countDown(a, x), x].join("/");
  return y + " " + z + " " + w;
}
function own(a: Uint8Array): string {
  let n = 4;
  const s = countDown(a, n), t = countDown(a, n + 1);
  return n + " " + s + " " + t;
}
function overlap(): string {
  const a = new Uint8Array(12).fill(3);
  const n = copy(a, a, 11, 1), m = copy(a, a.subarray(2), 20, 0);
  return n + " " + m + " " + a.join();
}
function again(a: Uint8Array): string {
  let r = "";
  for (let i = 0; i < 4; i++) r += runs(a, i) + ",";
  return r;
}
function early(a: Uint8Array): number {
  const r = late + countDown(a, 4);
  let late = 1;
  return r + late;
}
function earlyVar(a: Uint8Array): number {
  const r = v * 2 + countDown(a, 4);
  var v = 3 * a.length;
  return r + v;
}
const b = new Uint8Array([7, 7, 9, 1, 1, 1, 0, 4]);
show("build", () => build([5, 3, 9, 1, 7, 7, 2, 8, 0, 4, 6, 6, 11, 10, 12, 4294967295, -1, 2 ** 32 + 3]));
const pages = new Uint32Array(3 * W);
for (let p = 0; p < 3; p++) for (let i = 0; i < 6; i++) { pages[p * W + 1] = 6; pages[p * W + 2 + i] = i * 10 + p; }
for (const k of [0, 11, 55, 1e9, NaN, -1, 0.5]) show("find " + k, () => find(pages, 1, k));
show("find off", () => find(pages, 0.5, 10));
show("find far", () => find(pages, 1e17, 10));
show("order", () => order(b));
show("own", () => own(b));
show("overlap", overlap);
show("again", () => again(b));
show("early", () => early(b));
show("earlyVar", () => earlyVar(b));
show("missing", () => (total as any)(new Float64Array([1.5, 2.5])));
show("undefined", () => total(new Float64Array([1.5, 2.5]), 3));
show("negative zero", () => 1 / total(new Float64Array([-0, -0]), 0));

// Detached and shrunk arrays read `undefined`.
function gone(a: Uint8Array): string {
  const before = countDown(a, 4);
  structuredClone(a.buffer, { transfer: [a.buffer as ArrayBuffer] });
  return before + " " + countDown(a, 4) + " " + copy(a, a, 3, 0) + " " + a.length;
}
show("gone", () => gone(new Uint8Array([1, 2, 3, 4])));
function shrunk(): string {
  const buf = new (ArrayBuffer as any)(8, { maxByteLength: 16 });
  const a = new Uint8Array(buf);
  a.fill(2);
  const x = countDown(a, 8);
  buf.resize(4);
  const y = countDown(a, 8);
  buf.resize(16);
  return x + " " + y + " " + countDown(a, 16);
}
show("shrunk", shrunk);

// The annotation is wrong: a plain array, a string, a proxy with effects.
const log: string[] = [];
const spy = new Proxy([1, 2, 3], {
  get(t, k) { log.push("get " + String(k)); return Reflect.get(t, k); },
  set(t, k, v) { log.push("set " + String(k)); return Reflect.set(t, k, v); },
});
function wrong(a: any): string {
  const g = 2;
  const r = g + 1 + countDown(a, 3);
  return r + " " + copy(a, a, 2, 1);
}
show("array", () => wrong([1, "x", 3]));
show("proxy", () => wrong(spy));
show("number", () => wrong(7));
show("frozen", () => wrong(Object.freeze([1, 2, 3])));
show("null", () => wrong(null));
out.push(log.join());

// A value the loop converts can run code that changes the caller's locals.
let shared = 10;
const evil: any = { valueOf() { shared += 5; return 2; } };
function converting(a: Uint8Array): string {
  const r = shared + countDown(a, evil) + shared;
  return r + " " + shared;
}
show("converting", () => converting(b));
// Behind arithmetic with a product of a named constant: a page walk. The
// product is a Number, or the BigInt throws before the helper reads.
const WORDS = 2, LATE_SEEN: string[] = [];
function pageWalk(a: Uint8Array, p: number, n: any): string {
  let s = "";
  for (let i = 0; i < 3; i++) {
    const g = p * WORDS, h = g - p, w = WORDS * h;
    p = a[g + 1 + 2 * countDown(a, n)];
    s += p + "/" + a[h + w + countDown(a, n)] + " ";
  }
  return s;
}
show("walk", () => pageWalk(new Uint8Array([0, 1, 0, 1, 0, 0, 0, 0]), 1, 0));
show("walk far", () => pageWalk(new Uint8Array([9, 9, 9]), 2 ** 40, 2));
show("walk half", () => pageWalk(new Uint8Array([9, 9, 9]), 0.25, 2));
show("walk NaN", () => pageWalk(new Uint8Array([9, 9, 9]), "x" as any, 2));
show("walk text", () => pageWalk(new Uint8Array([1, 0, 1, 1, 1, 1, 1, 1]), "1" as any, 0));
show("walk bigint", () => pageWalk(new Uint8Array(4), 1n as any, { valueOf() { LATE_SEEN.push("read"); return 1; } }));
show("walk bigint order", () => LATE_SEEN.length);
show("walk proxy", () => { log.length = 0; const r = pageWalk(spy as any, 1, 1); return r + log.join(); });
// `r = r + helper()`: the local is read before the helper runs. Code the
// helper runs changes it only where a closure writes it.
function added(a: Uint8Array, n: any): string {
  let r = 1, q = 1;
  const change: any = { valueOf() { q += 100; return n; } };
  for (let i = 0; i < 3; i++) { r = r + countDown(a, i); q = q + countDown(a, change) + q; }
  return r + " " + q;
}
show("added", () => added(b, 2));
function outer(a: Uint8Array): string {
  let t = 1;
  const inner = (n: any) => { let r = 5; r = r + countDown(a, n); t = t + countDown(a, n) + r; return r; };
  t = t + countDown(a, { valueOf() { inner(2); return 3; } } as any) + t;
  return inner(1) + " " + t;
}
show("outer", () => outer(b));
// A checksum of pages: the running value goes through a local of the copy.
function crcPage(crc: number, page: Uint8Array, table: Uint32Array): number {
  let c = crc;
  for (let i = 0; i < 64; i++) c = (c >>> 8) ^ table[(c ^ page[i]) & 255];
  return c;
}
function crcPages(page: Uint8Array, table: Uint32Array, n: number): number {
  let crc = -1;
  for (let i = 0; i < n; i++) crc = crcPage(crc, page, table);
  return crc >>> 0;
}
function crcFrom(seed: number, page: Uint8Array, table: Uint32Array, n: number): string {
  let last = 0, seen = "";
  for (let i = 0; i < n; i++) {
    let c = seed;
    for (let j = 0; j < 0; j++) c = c ^ table[j];
    seen += c + "/";
    for (let j = 0; j < 64; j++) c = (c >>> 8) ^ table[(c ^ page[j]) & 255];
    last = last ^ c;
  }
  return seen + last;
}
const table = new Uint32Array(256).map((_, i) => {
  for (let k = 0; k < 8; k++) i = i & 1 ? (i >>> 1) ^ 0x82f63b78 : i >>> 1;
  return i;
});
const bytes = new Uint8Array(64).map((_, i) => i * 7 + 3);
show("crc", () => [0, 1, 2, 3].map((n) => crcPages(bytes, table, n)).join());
for (const s of [0, -0, 1.5, -1, 4294967295, 2 ** 40 + 9, NaN]) show("crc from " + s, () => crcFrom(s, bytes, table, 3));
function* gen(a: Uint8Array): Generator<number> {
  for (let i = 0; i < 3; i++) { yield i + countDown(a, i + 1); copy(a, a, 2, i); }
}
show("generator", () => [...gen(new Uint8Array([1, 2, 3, 4]))].join());
async function later(a: Uint8Array): Promise<string> {
  const x = countDown(a, 2);
  await null;
  return x + " " + countDown(a, 3);
}
later(b).then((r) => { out.push("async " + r); console.log(out.join("\n")); });
