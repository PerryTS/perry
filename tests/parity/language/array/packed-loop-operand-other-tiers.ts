// The same question for the other guarded loop copies: typed arrays, string
// arrays, records. An object operand may detach, shorten or replace what the
// entry test looked at.
function ta(t: Float64Array, x: any): any { let s = 0; for (let i = 0; i < t.length; i++) s += t[i] * x; return s; }
function taStore(t: Float64Array, x: any, n: number): void { for (let i = 0; i < n; i++) t[i] = x * 2; }
function bytes(b: Uint8Array, x: any): void { for (let i = 0; i < b.length; i++) b[i] = (b[i] + x) & 255; }
function bytesTyped(b: Uint8Array, x: number): number { let s = 0; for (let i = 0; i < b.length; i++) s = s + b[i] * x; return s; }
function two(p: Int32Array, q: Int32Array, x: any, n: number): number { let s = 0; for (let i = 0; i < n; i++) { p[i] = q[i] + x; s += p[i]; } return s; }
function lens(w: string[], acc: any): any { for (let i = 0; i < 64; i++) acc = acc + w[i & 7].length; return acc; }
function lensMul(w: string[], x: any): any { let s = 0; for (let i = 0; i < w.length; i++) s += w[i].length * x; return s; }
class P { v: number; w: number; constructor(v: number) { this.v = v; this.w = 1; } }
function recs(ps: P[], x: any): any { let s = 0; for (let i = 0; i < ps.length; i++) s += ps[i].v * x; return s; }
function recStore(ps: P[], x: any): void { for (let i = 0; i < ps.length; i++) ps[i].v = x * 2; }
function forOf(a: number[], x: any): any { let s = 0; for (const v of a) s += v * x; return s; }
function nested(m: number[][], x: any): any { let s = 0; for (let i = 0; i < m.length; i++) for (let j = 0; j < m[i].length; j++) s += m[i][j] * x; return s; }
function whileLoop(a: number[], x: any): any { let s = 0, i = 0; while (i < a.length) { s += a[i] * x; i++; } return s; }
class Acc { total = 0; k = 2; run(a: number[], x: any): void { for (let i = 0; i < a.length; i++) this.total += a[i] * x; } }

const words = () => ["a", "bb", "ccc", "dddd", "e", "ff", "ggg", "hhhh"];
const pts = () => [1, 2, 3, 4, 5, 6].map((v) => new P(v));
const ns = () => [1.5, 2.5, 3.5, 4.5, 5.5, 6.5];
function run(name: string, f: (x: any) => any, act: (c: number) => void, after: () => string): void {
  let c = 0; const x = { valueOf() { c++; act(c); return 2; } };
  let r = ""; try { r = String(f(x)); } catch (e) { r = (e as Error).constructor.name; }
  console.log(name, r, c, after());
}
for (const detach of [false, true]) {
  { const t = Float64Array.from(ns()); run("ta " + detach, (x) => ta(t, detach ? x : 2), (c) => { if (c === 2) structuredClone(t.buffer, { transfer: [t.buffer] }); }, () => t.length + ":" + (t.length ? t.join() : "")); }
  { const t = Float64Array.from(ns()); run("taStore " + detach, (x) => taStore(t, detach ? x : 2, 6), (c) => { if (c === 2) structuredClone(t.buffer, { transfer: [t.buffer] }); }, () => t.length + ":" + (t.length ? t.join() : "")); }
  { const t = Uint8Array.from([1, 2, 3, 4, 5]); run("bytes " + detach, (x) => bytes(t, detach ? x : 2), (c) => { if (c === 2) structuredClone(t.buffer, { transfer: [t.buffer] }); }, () => t.length + ":" + (t.length ? t.join() : "")); }
  { const t = Uint8Array.from([1, 2, 3, 4, 5]); run("bytesTyped " + detach, (x) => bytesTyped(t, detach ? x : 2), (c) => { if (c === 2) structuredClone(t.buffer, { transfer: [t.buffer] }); }, () => t.length + ":" + (t.length ? t.join() : "")); }
  { const p = new Int32Array(5), q = Int32Array.from([1, 2, 3, 4, 5]); run("two " + detach, (x) => two(p, q, detach ? x : 2, 5), (c) => { if (c === 2) structuredClone(q.buffer, { transfer: [q.buffer] }); }, () => p.join() + "/" + q.length); }
}
{ const w = words(); run("lens", (x) => lens(w, x), (c) => { if (c === 1) (w as any)[3] = { length: "L" }; }, () => String(w.length)); }
{ const w = words(); run("lensMul", (x) => lensMul(w, x), (c) => { if (c === 2) (w as any)[3] = [1, 2, 3, 4, 5, 6, 7]; if (c === 5) w.length = 6; }, () => String(w.length)); }
{ const p = pts(); run("recs short", (x) => recs(p, x), (c) => { if (c === 2) p.length = 4; }, () => String(p.length)); }
{ const p = pts(); run("recs other", (x) => recs(p, x), (c) => { if (c === 2) (p as any)[3] = { w: 9, v: 100 }; }, () => String(p.length)); }
{ const p = pts(); run("recs string", (x) => recs(p, x), (c) => { if (c === 2) (p as any)[3].v = "7"; }, () => String(p.length)); }
{ const p = pts(); run("recStore frozen", (x) => recStore(p, x), (c) => { if (c === 2) Object.freeze(p[3]); }, () => p.map((q) => q.v).join()); }
{ const p = pts(); run("recStore other", (x) => recStore(p, x), (c) => { if (c === 2) (p as any)[3] = { w: 9, v: 100 }; }, () => p.map((q) => q.v + "," + q.w).join()); }
{ const a = ns(); run("forOf short", (x) => forOf(a, x), (c) => { if (c === 2) a.length = 3; }, () => String(a.length)); }
{ const a = ns(); run("forOf str", (x) => forOf(a, x), (c) => { if (c === 2) (a as any)[4] = "9"; }, () => String(a.length)); }
{ const m = [ns(), ns(), ns()]; run("nested", (x) => nested(m, x), (c) => { if (c === 3) m[0].length = 4; if (c === 7) m.length = 2; }, () => String(m.length)); }
{ const a = ns(); run("while", (x) => whileLoop(a, x), (c) => { if (c === 2) a.length = 4; if (c === 3) (a as any)[3] = "4"; }, () => String(a.length)); }
{ const a = ns(), k = new Acc(); run("field acc", (x) => k.run(a, x), (c) => { if (c === 2) a.length = 4; if (c === 3) k.total = 1000; }, () => String(k.total)); }
// Module-level bindings as operands.
let g: any = 2; let ga: any[] = ns();
function globals(n: number): void { for (let i = 0; i < n; i++) ga[i] = g * 2; }
globals(6); console.log("globals number", ga.join());
{ let c = 0; g = { valueOf() { c++; if (c === 2) ga.length = 1; return 1; } }; ga = ns(); globals(6); console.log("globals object", c, ga.length, ga.join()); }
{ let c = 0; g = { valueOf() { c++; if (c === 2) ga = [7]; return 1; } }; ga = ns(); const old = ga; globals(6); console.log("globals rebound", c, ga.join(), old.join()); }
