// Integer webs (INT64D phases 1 and 2): the integer-valued locals of one body that meet in copies, integer
// operations and compares are carried as integers together or as doubles together. Every line must
// print what node prints whichever way each web is decided.
function show(name: string, ...v: unknown[]): void {
  console.log(name + ": " + v.map((x) => (Object.is(x, -0) ? "-0" : String(x))).join(" "));
}

// --- -0: a value that may be -0 keeps its sign through a web
function half(x: number): number { return (x | 0) === 7 ? 1 : x * 0.5; }
{ let s = ""; for (let i = 0; i < 3; i++) s += Object.is(half(i * -1), -0) + " "; show("nz.half", s); }
function half3(x: number): number { const k = (x & 3) + (x & 1) + (x & 7); return (x | 0) === 7 ? k : x * 0.5; }
{ let s = ""; for (let i = 0; i < 3; i++) s += Object.is(half3(i * -1), -0) + " "; show("nz.half3", s); }
function scan(d: number[], n: number, limit: number): number { let s = 0; for (let i = 0; i < n; i++) { if (i < limit) s += d[i]; } return s + 1 / limit; }
{ const data = [1, 2, 3]; let s = ""; for (let i = 0; i < 2; i++) { const v = i * -1; s += scan(data, 3, v) + " "; } show("nz.scan", s); }
function asg(n: number): number { let s = 0; for (let i = 0; i < 4; i++) { let x = 0; if (Object.is((x = i * n), -0)) s += 100; s += x === 0 ? 1 : 0; s += (x & 3) + (x & 1); } return s; }
function asgdiv(n: number): string { let o = ""; for (let i = 0; i < 2; i++) { let x = 1; const q = 1 / (x = i * n); o += q + ":" + ((x & 3) + (x & 1)) + " "; } return o; }
function argo(x: number): string { const k = (x & 3) + (x & 1) + (x & 7); return k + ":" + (1 / arguments[0]); }
function cap(x: number): string { const f = () => 1 / x; return ((x & 3) + (x & 1)) + ":" + f(); }
function hole(c: number): number { let x = c === 1 ? -0 : 3; let s = 0; for (let i = 0; i < 3; i++) { s += (x & 3) + (7 % (x + 1)) + (x === 0 ? 10 : 0) + (x > 0 ? 1 : 0); } return s; }
function ret(i: number, n: number): number { return i * n; }
function useret(n: number): string { let o = ""; for (let i = 0; i < 2; i++) { const r = ret(i, n); o += ((r & 3) + (r & 1)) + "/"; } return o + 1 / ret(0, n); }
show("nz.mix", asg(-1), asg(-2), asgdiv(-1), asgdiv(-2), argo(0 * -1), argo(2), cap(0 * -1), cap(3), hole(1), hole(2), useret(-1), useret(-3));
function zeros(n: number): string {
  let o = "";
  for (let i = 0; i < 2; i++) {
    const a = 0 * -n, b = -n % n, c = -i, d = Math.round(-0.2 * n) * i;
    const ka = (a & 1) + (b & 1) + (c & 1) + (d & 1);
    o += ka + "," + Object.is(a, -0) + "," + 1 / b + "," + Object.is(c, -0) + "," + 1 / d + ";";
  }
  return o;
}
show("nz.zeros", zeros(1), zeros(3));
const zfield = { v: 0 }; let zglobal = 0; const zelems = [0, 0];
function zborders(n: number): string {
  let o = "";
  for (let i = 0; i < 2; i++) {
    const x = i * n; const k = (x & 3) + (x & 1);
    zfield.v = x; zglobal = x; zelems[i] = x;
    o += k + ":" + 1 / zfield.v + ":" + 1 / zglobal + ":" + 1 / zelems[i] + " ";
  }
  return o;
}
show("nz.borders", zborders(-1), zborders(2));

// --- bounds: a counter and a sum across 2^31, sums and products at 2^53
function across(a: number[], u: Uint8Array, from: number, to: number): string {
  let s = 0, hits = 0, o = "";
  for (let i = from; i < to; i++) { s += i & 15; if (a[i] !== undefined) hits += a[i]; if (u[i] === undefined) hits++; o += (i | 0) + ","; }
  return s + " " + hits + " " + o;
}
{ const a: number[] = []; a[2147483647] = 5; show("bound.i31", across(a, new Uint8Array(16), 2147483643, 2147483653)); }
function sum32(n: number): string {
  let a = 2147483640, b = 2147483600, o = "";
  for (let i = 0; i < n; i++) { const c = a + b; const d = a + i; o += c + "/" + d + "/" + (d | 0) + "/" + (c > d) + " "; a++; b += 13; }
  return o;
}
show("bound.sum32", sum32(9));
function neg32(n: number): string {
  let a = -2147483645, o = "";
  for (let i = 0; i < n; i++) { const c = a - i; const d = -a; o += c + "/" + d + "/" + (c | 0) + "/" + (d >>> 0) + " "; a--; }
  return o;
}
show("bound.neg32", neg32(6));
function sum53(k: number): string {
  let o = "";
  for (let i = 0; i < 4; i++) { const big = 9007199254740990 + i * k; const p = big + 1; o += big + "/" + p + "/" + (p === big) + " "; }
  return o;
}
show("bound.sum53", sum53(1));
function prod53(a: number, b: number): string { let o = ""; for (let i = 0; i < 3; i++) { const p = (a + i) * b; o += p + "/" + (p % 7) + " "; } return o; }
show("bound.prod53", prod53(94906265, 94906265), prod53(94906266, 94906267), prod53(46340, 46341), prod53(-46341, 46341));

// --- NaN and undefined entering a candidate
function pastEnd(u: Int32Array, n: number): string {
  let o = "";
  for (let i = 0; i < n; i++) { const v = u[i]; const w = v + 1; o += w + "/" + (v < 2) + "/" + (v === v) + "/" + (v | 0) + " "; }
  return o;
}
show("nan.pastEnd", pastEnd(new Int32Array([1, -2147483648, 2147483647]), 5));
function early(n: number): string { let x; let o = ""; for (let i = 0; i < n; i++) { o += (x as unknown as number) + 1 + "/"; x = i; } return o + x; }
show("nan.early", early(3));
function nanPartner(q: number, n: number): string { let c = 0, o = ""; for (let i = 0; i < n; i++) { if (i < q) c++; if (i >= q) c += 2; if (i == q) c += 100; o += (i > q) + ","; } return c + " " + o; }
show("nan.partner", nanPartner(NaN, 3), nanPartner(1.5, 3), nanPartner(2, 4));

// --- >>>: a uint32 result kept, compared, added, used as a key
function ushr(x: number): string {
  const u = x >>> 0; const d = u + u; const a: number[] = []; a[u] = 3; const t = new Uint8Array(4);
  let o = ""; for (let i = 0; i < 2; i++) { const v = (x + i) >>> 0; o += v + "/" + (v > 2147483647) + "/" + (v + 1) + "/" + (v >>> 1) + "/" + t[v] + " "; }
  return u + " " + d + " " + a[4294967295] + " " + a.length + " " + (u > x) + " " + o;
}
show("ushr", ushr(-1), ushr(-2), ushr(5));

// --- keys: negative and large keys are named properties, never "out of bounds"
function keys(k: number, n: number): string {
  const a: any = [10, 11, 12]; a[-1] = "minus one"; a[4294967295] = "max"; a[4294967296] = "over";
  const u: any = new Uint8Array(3); u[-1] = 9; u[4294967296] = 8;
  let o = "";
  for (let i = k; i < k + n; i++) o += a[i] + "/" + u[i] + " ";
  return o + a.length + " " + a[4294967295 + (k & 0)] + " " + a[4294967296 + (k & 0)] + " " + u[4294967296 + (k & 0)];
}
show("keys", keys(-2, 5), keys(2, 3));

// --- webs: integer uses only, double uses only, a tie, opposing sides at different depths
function intOnly(t: Int32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) { const j = i + 1; const k = j & 3; s = (s + t[k] + t[j & 1]) | 0; } return s; }
function dblOnly(n: number): number { let s = 0.5; for (let i = 0; i < n; i++) { const j = i + 1; s = s / j + j * 0.25; } return s; }
class Tie { v = [3, 1, 2, 0]; swap(i: number, j: number): void { const t = this.v[i]; this.v[i] = this.v[j]; this.v[j] = t; } run(): string { for (let i = 0; i < 3; i++) this.swap(i, i + 1); return this.v.join(""); } }
function depths(t: Int32Array, n: number): number {
  let acc = 0;
  for (let i = 0; i < n; i++) { const base = i * 2; let inner = 0; for (let j = 0; j < 4; j++) inner += t[(base + j) & 3]; acc += inner / (base + 1); }
  return acc;
}
show("webs", intOnly(new Int32Array([5, 6, 7, 8]), 9), dblOnly(5), new Tie().run(), depths(new Int32Array([1, 2, 3, 4]), 4));

// --- borders
function param(x: number, t: Int32Array): string { const k = (x & 3) + (x & 1); let s = 0; for (let i = 0; i < 2; i++) s += x + i; return k + ":" + s + ":" + t[x & 1]; }
{ const t = new Int32Array([4, 5]); show("border.param", param(7, t), param(2147483647, t), param(-2147483648, t), param(4294967297, t), param(2.5, t), param(-0, t), param(NaN, t)); }
function fact(n: number, acc: number): number { return n <= 1 ? acc : fact(n - 1, (acc * n) | 0); }
function fib(n: number): number { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
show("border.recursion", fact(12, 1), fact(13, 1), fib(20));
function capture(n: number): string { let c = 0; const bump = () => { c += 1073741824; }; let o = ""; for (let i = 0; i < n; i++) { bump(); const d = c + i; o += d + "/" + (d | 0) + " "; } return o; }
show("border.capture", capture(4));
let g = 0;
function bumpGlobal(): void { g += 1073741824; }
function global(n: number): string { let o = ""; for (let i = 0; i < n; i++) { const before = g; bumpGlobal(); const d = g - before + i; o += g + "/" + d + "/" + (g | 0) + " "; } return o; }
show("border.global", global(4));
async function asyncBody(n: number): Promise<string> { let s = 0, o = ""; for (let i = 0; i < n; i++) { s += i; await null; const k = s + 2147483646; o += k + "/" + (k | 0) + " "; } return o; }
function* genBody(n: number): Generator<number> { let s = 2147483646; for (let i = 0; i < n; i++) { s += i; yield s; } }
show("border.generator", [...genBody(4)].join(","));
function ret32(i: number): number { return i + 2147483640; }
function useRet(n: number): string { let o = ""; for (let i = 0; i < n; i++) { const r = ret32(i); const k = r & 15; o += r + "/" + k + "/" + (r + r) + " "; } return o; }
show("border.return", useRet(10));
function assignValue(n: number): string { let x = 0, o = ""; for (let i = 0; i < n; i++) { const y = (x = i * 3) + 1; const z = x++ + x; o += y + "/" + z + "/" + (x & 7) + " "; } return o; }
show("border.assign", assignValue(4));
function minmax(a: number, b: number): string { let o = ""; for (let i = 0; i < 3; i++) { const lo = Math.min(a + i, b), hi = Math.max(a, b - i); o += lo + "/" + hi + "/" + ((lo & 7) + (hi & 7)) + " "; } return o; }
show("border.minmax", minmax(3, 5), minmax(2147483646, -2147483648), minmax(0, -0));
function rem(a: number, b: number): string { let o = ""; for (let i = 0; i < 3; i++) { const r = (a + i) % b, m = (a + i) * b; o += r + "/" + (r & 3) + "/" + m + " "; } return o; }
show("border.rem", rem(7, 3), rem(-7, 3), rem(-3, 3), rem(5, 0), rem(65536, 65536));

// --- int64 webs (INT64D phase 2): a member past int32 is carried as an i64; inside ±(2^53 - 1) only.
function cross31(): string {
  const u = new Uint8Array(4), a = [1, 2, 3]; let o = "";
  for (let p = 2147483643; p < 2147483653; p++) { const k = p - 2147483643; u[k & 3] = p & 255; o += p + ":" + u[p] + ":" + a[p] + ":" + a[k] + ":" + u[k & 3] + " "; }
  return o;
}
show("wide.cross31", cross31());
function cross32(n: number): string {
  let o = "", s = 0;
  for (let p = 4294967290; p < 4294967290 + n; p++) { s += p & 255; o += p + "/" + (p | 0) + "/" + (p >>> 0) + "/" + (p - 4294967296) + " "; }
  return o + s;
}
show("wide.cross32", cross32(12));
function near53(start: number, n: number): string { let s = start, o = "", k = 0; for (let i = 0; i < n; i++) { s += 1; k += s & 7; o += s + " "; } return o + k; }
show("wide.near53", near53(9007199254740985, 6), near53(9007199254740988, 6), near53(-9007199254740988, 6));
function down53(n: number): string { let s = -9007199254740986, o = "", k = 0; for (let i = 0; i < n; i++) { s -= 1; k += s & 7; o += s + " "; } return o + k; }
show("wide.down53", down53(8));
function wideProd53(n: number): string { let o = "", k = 0; for (let i = 0; i < n; i++) { const m = 94906263 + i, sq = m * m, t = sq - 9007199254740000; k += (m & 7) + (t & 7); o += sq + "/" + t + " "; } return o + k; }
show("wide.prod53", wideProd53(4));
function wideZero(n: number): string {
  let x = 4294967296, o = "";
  for (let i = 0; i < n; i++) { const d = x - 4294967296 - i, z = d * -1, y = (x & 15) + (d & 3); o += Object.is(z, -0) + "/" + 1 / z + "/" + Object.is(d, -0) + "/" + y + " "; x += 1; }
  return o;
}
show("wide.zero", wideZero(3));
function wideNaN(t: Int32Array, f: Float64Array): string {
  let o = "";
  for (let p = 4294967294; p < 4294967298; p++) {
    const q = t[p & 7], r = t[p], h = f[p & 3];
    o += (p < h) + "," + (p >= h) + "," + (p === r) + "," + (p + r) + "," + (p > q) + "," + (p - 4294967295 === q) + "," + (p < 4294967295.5) + "," + (p == 4294967296) + " ";
  }
  return o;
}
show("wide.nan", wideNaN(new Int32Array([0, 1, 2, 3, 4, 5, 6, 7]), new Float64Array([NaN, 4294967296.5, Infinity, -0])));
function wideKeys(): string {
  const a: any = [10, 20, 30]; a[-1] = "neg"; a[4294967295] = "max"; a[4294967296] = "over";
  const u = new Uint8Array([7, 8, 9]); let o = "";
  for (let p = 4294967293; p < 4294967299; p++) { const k = p - 4294967296; o += a[k] + ":" + u[k] + ":" + a[p] + ":" + u[p] + ":" + (p & 3) + " "; }
  return o + a.length;
}
show("wide.keys", wideKeys());
function wideUshr(n: number): string {
  const a: any = [1, 2, 3]; a[4294967295] = "top"; let o = "";
  for (let i = 0; i < n; i++) { const v = (i - 1) >>> 0, w = v + v, c = v > 2147483647; o += v + "/" + w + "/" + c + "/" + a[v] + "/" + (w & 7) + " "; }
  return o;
}
show("wide.ushr", wideUshr(3));
function wideMinMax(a: number, b: number): string {
  let o = "";
  for (let i = 0; i < 3; i++) { const lo = Math.min(a + i, b), hi = Math.max(a, b - i), m = Math.min(lo, hi, 4294967297); o += lo + "/" + hi + "/" + m + "/" + ((lo & 7) + (hi & 7) + (m & 7)) + " "; }
  return o;
}
show("wide.minmax", wideMinMax(4294967295, 4294967297), wideMinMax(-4294967297, 3), wideMinMax(4294967296, NaN), wideMinMax(0, -0));
function wideParam(base: number, n: number, t: Int32Array): string { let o = "", s = 0; for (let i = 0; i < n; i++) { const p = base + i; s += t[p & 3] + (base & 1); o += p + "/" + (p & 1023) + " "; } return o + s; }
{ const t = new Int32Array([1, 2, 3, 4]); show("wide.param", wideParam(4294967295, 3, t), wideParam(-4294967298, 3, t), wideParam(9007199254740989, 4, t), wideParam(2.5, 2, t), wideParam(NaN, 1, t), wideParam(-0, 1, t)); }
function wideUpdate(): string { let x = 4294967295, o = ""; for (let i = 0; i < 3; i++) { const a = x++, b = ++x, c = x--, d = --x; o += a + "/" + b + "/" + c + "/" + d + "/" + (x & 7) + " "; x += 3; } return o; }
show("wide.update", wideUpdate());
function wideView(v: DataView, n: number): string {
  let o = "";
  for (let p = 4294967296; p < 4294967296 + n; p++) {
    const k = p - 4294967296;
    try { o += v.getUint8(k) + "/" + v.getUint16(p - 4294967295, true) + " "; } catch (e) { o += (e as Error).name + " "; }
    try { o += v.getUint8(p) + " "; } catch (e) { o += (e as Error).name + " "; }
  }
  return o;
}
show("wide.view", wideView(new DataView(new Uint8Array([1, 2, 3, 4]).buffer), 5));
function wideVar(n: number): string { var v = 4294967296; let o = ""; for (let i = 0; i < n; i++) { var v = v + (i & 1) + 1; o += v + "/" + (v & 3) + " "; } return o; }
show("wide.var", wideVar(4));
function wideCmp(n: number): string {
  let lo = 4294967296, hi = 4294967296 + n, small = 3, o = "";
  while (lo + 2 <= hi) { const mid = lo + ((hi - lo) >> 1); o += (mid > small) + "/" + (small - mid < 0) + "/" + (mid & 3) + " "; if ((mid & 1) === 0) lo = mid + 1; else hi = mid - 1; small++; }
  return o + lo + "/" + hi;
}
show("wide.cmp", wideCmp(40));
function wideTree(data: Uint8Array, base: number, n: number): number {
  let h = 0;
  for (let pos = base; pos < base + n; pos++) {
    let cand = pos - (pos & 7) - 1, len = 0; const max = Math.min(8, base + n - pos), key = pos + 4294967296;
    while (pos - cand <= 16 && cand >= base) { while (len < max && data[cand - base + len] === data[pos - base + len]) len++; if (len >= max) break; cand -= 3; }
    h = (h * 31 + len + (key & 255) + (cand & 15)) | 0;
  }
  return h;
}
{ const d = new Uint8Array(64); for (let i = 0; i < 64; i++) d[i] = (i * 7) & 3; show("wide.tree", wideTree(d, 0, 40), wideTree(d, 4294967290, 40)); }

// --- INT64D4 (CWN conditions): `=== undefined` / `== null` of an i64 member is decided by its type
function wideUndef(n: number): string {
  let x = 4294967296, o = "", k = 0;
  for (let i = 0; i < n; i++) { x += i + 1; k += x & 7; o += (x === undefined) + "/" + (x !== undefined) + "/" + (x == null) + "/" + (x != null) + "/" + (undefined === x) + "/" + (null != x) + "/" + (x === null) + "/" + (x !== null) + " "; }
  return o + k;
}
show("wide.undef", wideUndef(3));
function wideDefault(base: number, step = 4294967296, flags = 0): string { let p = step, o = ""; for (let i = 0; i < 3; i++) { p += base + (flags & 1); o += p + "/" + (p & 7) + " "; } return o + (step === undefined) + (flags !== undefined); }
show("wide.default", wideDefault(1), wideDefault(2, undefined, 3), wideDefault(3, 5), wideDefault(4, 4294967297, undefined));
// --- a member that may be -0 where an observer sees it: 1/x, Object.is, Math.sign, String, and past a border
function wideNz(n: number, k: number): string {
  let x = 4294967296, o = "";
  for (let i = 0; i < n; i++) {
    const d = x - 4294967296 - i, z = d * -k, m = -0 * k, w = z + m;
    o += 1 / z + "/" + Object.is(z, -0) + "/" + Math.sign(z) + "/" + Object.is(Math.sign(z), -0) + "/" + String(m) + "/" + Object.is(m, -0) + "/" + Object.is(w, -0) + "/" + ((x & 3) + (d & 1)) + " ";
    x += 1;
  }
  return o;
}
show("wide.nz", wideNz(3, 5), wideNz(2, -5), wideNz(2, 0));
function nzSeen(v: number): string { return Object.is(v, -0) + "/" + 1 / v + "/" + Math.sign(v) + "/" + String(v); }
function nzMake(x: number, k: number): number { const d = x - 4294967296; return d * k; }
class NzBox { f = 0; set(x: number, k: number): void { const d = (x - 4294967296) * k; this.f = d; } }
function wideNzBorder(n: number): string {
  let x = 4294967296, o = ""; const b = new NzBox();
  for (let i = 0; i < n; i++) { const d = (x - 4294967296 - i) * -1; b.set(x - i, -1); const r = nzMake(x - i, -3); o += nzSeen(d) + "," + nzSeen(r) + "," + nzSeen(b.f) + "," + Object.is(b.f, -0) + "," + (x & 7) + " "; x += 1; }
  b.set(4294967299, -2);
  return o + nzSeen(b.f) + "," + nzSeen(nzMake(4294967295, 4));
}
show("wide.nzborder", wideNzBorder(3));
// --- an exact result that leaves ±(2^53 - 1) rounds as a double does
function edge53(n: number): string {
  let a = 4503599627370495, b = 4503599627370490, o = "", k = 0;
  for (let i = 0; i < n; i++) { const s = a + b, d = a * 2, e = s + s, g = -a - b - 3; k += (s & 7) + (d & 7) + (a & 3) + (b & 3) + (g & 7); o += s + "/" + d + "/" + e + "/" + g + " "; a += 1; b += 3; }
  return o + k;
}
show("wide.edge53", edge53(6));
function lit53(n: number): string { let s = 9007199254740988, o = "", k = 0; for (let i = 0; i < n; i++) { s += 1; k += s & 7; o += s + " "; } return o + k; }
show("wide.lit53", lit53(7));
function lit53down(n: number): string { let s = -9007199254740988, o = "", k = 0; for (let i = 0; i < n; i++) { s -= 1; k += s & 7; o += s + " "; } return o + k; }
show("wide.lit53down", lit53down(7));
// --- an index below an Array length: the key and the test are integers (for-of, for, a store)
class Ball { v: number; constructor(v: number) { this.v = v; } hit(): boolean { this.v += 3; return (this.v & 1) === 0; } }
function walkBalls(n: number): string {
  const balls: Ball[] = new Array(n); for (let q = 0; q < n; q += 1) balls[q] = new Ball(q);
  let c = 0, o = "";
  for (const b of balls) { if (b.hit()) c += 1; }
  for (let i = 0; i < balls.length; i++) { if (balls[i].hit()) c += 2; if (i === 3) balls.length = n - 2; }
  for (let i = 0; i < balls.length + 2; i += 1) { const b = balls[i]; o += (b === undefined ? "u" : b.v) + ","; }
  const nums: number[] = []; for (let i = 0; i < n; i++) nums.push(i * 3);
  for (let i = 0; i < nums.length; i++) { nums[i] = nums[i] + i; if (i === 2) nums.pop(); }
  return o + c + "/" + nums.join(".") + "/" + balls.length;
}
show("wide.walk", walkBalls(7), walkBalls(0), walkBalls(1));

asyncBody(4).then((s) => show("border.async", s));
