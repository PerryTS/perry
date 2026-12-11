// R-TA-SITE: element get/set on typed-array owners the whole-program facts prove
// (a const local, a `K | null` binding, a class field, a reassigned module binding).
// The inline arm must keep every case of TypedArraySetElement / TypedArrayGetElement.
class H { a: Float64Array; constructor(a: Float64Array) { this.a = a; } }
class HI { i: Int32Array; u: Uint32Array; u8: Uint8Array; c: Uint8ClampedArray; f: Float32Array;
  constructor() { this.i = new Int32Array(2); this.u = new Uint32Array(2); this.u8 = new Uint8Array(2);
    this.c = new Uint8ClampedArray(8); this.f = new Float32Array(3); } }
let conv = 0;
const vo = { valueOf(): number { conv++; return 7; } };
function show(tag: string, x: any): void { console.log(tag + " " + (Object.is(x, -0) ? "-0" : String(x))); }
const N = Number(process.argv[2] || "4");

function f64Cases(): void {
  const a = new Float64Array(4);
  let b: Float64Array | null = null;
  if (a.length > 0) b = new Float64Array(4);
  const h = new H(new Float64Array(4));
  if (b === null) return;
  // out-of-range store: no-op, but ToNumber runs (valueOf observed)
  conv = 0; (a as any)[10] = vo; (b as any)[10] = vo; (h.a as any)[10] = vo; (a as any)[-1] = vo; (a as any)[1.5] = vo;
  (b as any)[-1] = vo; (h.a as any)[2.5] = vo;
  show("oob-conv", conv); show("oob-len", a.length + b.length + h.a.length);
  // in-range object value converts once
  conv = 0; (a as any)[0] = vo; (b as any)[0] = vo; (h.a as any)[0] = vo; show("inr-conv", conv); show("inr-val", a[0] + b[0] + h.a[0]);
  // negative zero kept by Float64Array
  a[1] = -0; b[1] = -0; h.a[1] = -0; show("f64-negzero-a", a[1]); show("f64-negzero-b", b[1]); show("f64-negzero-h", h.a[1]);
  // NaN
  a[2] = NaN; b[2] = 0 / 0; h.a[2] = Math.sqrt(-1); show("nan", [a[2], b[2], h.a[2]].map(x => Number.isNaN(x)).join(","));
  // string key "-0" is a canonical numeric string: no-op; numeric -0 key is index 0
  a[3] = 1; (a as any)["-0"] = 9; show("str-neg0", a[3] + "," + a[0]); (a as any)[-0] = 11; show("num-neg0", a[0]);
  b[3] = 1; (b as any)["-0"] = 9; show("str-neg0-b", b[3] + "," + b[0]); (b as any)[-0] = 12; show("num-neg0-b", b[0]);
  (h.a as any)["-0"] = 9; (h.a as any)[-0] = 13; show("neg0-h", h.a[0]);
  // string value converts
  (b as any)[3] = "12.5"; (h.a as any)[3] = "-4e1"; show("str-val", b[3] + "," + h.a[3]);
  // out-of-range reads: undefined
  show("oob-read", String((a as any)[4]) + String((b as any)[-1]) + String((h.a as any)[99]) + String((b as any)[1.5]));
  // a loop through the nullable binding
  let s = 0; for (let j = 0; j < N; j++) b[j] = j * 1.5; for (let j = 0; j < N; j++) s += b[j]; show("loop-b", s);
}
function intCases(): void {
  const i = new Int32Array(2); const u = new Uint32Array(2); const u8 = new Uint8Array(2); const c = new Uint8ClampedArray(8);
  const f = new Float32Array(3);
  i[0] = 4294967296 + 5; i[1] = -0; show("i32-wrap", i[0]); show("i32-negzero", i[1]);
  u[0] = -1; u[1] = 2.9; show("u32", u[0] + "," + u[1]);
  u8[0] = 257; u8[1] = -1.5; show("u8", u8[0] + "," + u8[1]);
  c[0] = 2.5; c[1] = 3.5; c[2] = -1; c[3] = 300; c[4] = NaN; c[5] = 0.5000001; c[6] = -0; c[7] = 254.5; show("clamped", Array.from(c).join(","));
  f[0] = 0.1; f[1] = 16777217; f[2] = 1e40; show("f32", f[0] + "," + f[1] + "," + f[2]);
  const h = new HI();
  h.i[0] = 4294967296 + 5; h.i[1] = -2147483649; show("i32-wrap-h", h.i[0] + "," + h.i[1]);
  h.u[0] = -1; h.u[1] = 1e10; show("u32-h", h.u[0] + "," + h.u[1]);
  h.u8[0] = 257; h.u8[1] = -1.5; show("u8-h", h.u8[0] + "," + h.u8[1]);
  h.c[0] = 2.5; h.c[1] = 3.5; h.c[2] = -1; h.c[3] = 300; h.c[4] = NaN; h.c[5] = 0.5000001; h.c[6] = 1.5; h.c[7] = 0.5;
  show("clamped-h", Array.from(h.c).join(","));
  h.f[0] = 0.1; h.f[1] = -0; h.f[2] = NaN; show("f32-h", h.f[0] + "," + (Object.is(h.f[1], -0) ? "-0" : h.f[1]) + "," + h.f[2]);
  let ub: Uint8ClampedArray | null = null; if (N > 0) ub = new Uint8ClampedArray(4);
  if (ub !== null) { ub[0] = 2.5; ub[1] = 255.5; ub[2] = -0.4; (ub as any)[3] = "7.5"; show("clamped-b", Array.from(ub).join(",")); }
}
let wv: Int32Array = new Int32Array(1);
function rebuild(n: number): number {
  wv = new Int32Array(3 * n);
  for (let k = 0; k < n; k++) { wv[3 * k] = k; wv[3 * k + 1] = -k; wv[3 * k + 2] = k * 4294967296 + 1; }
  let s = 0; for (let k = 0; k < 3 * n; k++) s += wv[k]; return s;
}
function detachCases(): void {
  // valueOf detaches the buffer: the store happens after conversion, finds the index invalid, is a no-op
  const a = new Float64Array(4); let b: Float64Array | null = null; if (a.length) b = new Float64Array(4);
  const det = { valueOf(): number { (a.buffer as any).transfer(); return 3; } };
  (a as any)[1] = det; show("detached-len", a.length); show("detached-read", String(a[1]));
  if (b === null) return;
  const det2 = { valueOf(): number { (b!.buffer as any).transfer(); return 3; } };
  let wrote = 0;
  for (let j = 0; j < 4; j++) { (b as any)[j] = j === 2 ? det2 : j; wrote++; }
  show("detached-midloop", b.length + "," + wrote + "," + String(b[0]));
  const h = new H(new Float64Array(4));
  const det3 = { valueOf(): number { (h.a.buffer as any).transfer(); return 5; } };
  for (let j = 0; j < 4; j++) (h.a as any)[j] = j === 1 ? det3 : j + 1;
  show("detached-field", h.a.length + "," + String(h.a[0]));
}
function frozenCases(): void {
  const e = new Float64Array(0); Object.freeze(e); (e as any)[0] = 1; show("frozen-empty", e.length + "," + String(e[0]));
  const g = new Float64Array(2);
  try { Object.freeze(g); show("frozen-full", "no-throw"); } catch (err) { show("frozen-full", (err as Error).constructor.name); }
  g[1] = 5; show("frozen-full-store", g[1]);
}
function resizableCases(): void {
  const buf = new (ArrayBuffer as any)(32, { maxByteLength: 64 }); const t = new Float64Array(buf);
  t[3] = 1; buf.resize(16); t[3] = 2; show("rs-len", t.length); show("rs-read", String(t[3])); buf.resize(64); show("rs-grow", t.length + "," + t[3]);
}
f64Cases(); intCases(); show("rebuild", rebuild(N)); detachCases(); frozenCases(); resizableCases();
