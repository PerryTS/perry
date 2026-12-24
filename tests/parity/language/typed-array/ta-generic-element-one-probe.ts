// Typed-array element [[Set]]/[[Get]] on the generic runtime path (R-ONE-PROBE): each receiver shape
// (const local, union let, class field, subarray view, length-tracking view, SharedArrayBuffer view) keeps
// TypedArraySetElement's order: ToNumber first, then the index check on the array as the conversion left it.
class H { a: Float64Array; constructor(a: Float64Array) { this.a = a; } }
let conv = 0;
const vo = { valueOf(): number { conv++; return 7; } };
function show(tag: string, x: any): void { console.log(tag + " " + (Object.is(x, -0) ? "-0" : String(x))); }

function f64Cases(): void {
  const a = new Float64Array(4);
  let b: Float64Array | null = null;
  if (a.length > 0) b = new Float64Array(4);
  const h = new H(new Float64Array(4));
  if (b === null) return;
  // out-of-range store: no-op, but ToNumber runs (valueOf observed)
  conv = 0; (a as any)[10] = vo; (b as any)[10] = vo; (h.a as any)[10] = vo; (a as any)[-1] = vo; (a as any)[1.5] = vo;
  show("oob-conv", conv); show("oob-len", a.length + b.length + h.a.length);
  // in-range object value converts
  conv = 0; (a as any)[0] = vo; (b as any)[0] = vo; (h.a as any)[0] = vo; show("inr-conv", conv); show("inr-val", a[0] + b[0] + h.a[0]);
  // negative zero kept by Float64Array
  a[1] = -0; b[1] = -0; h.a[1] = -0; show("f64-negzero-a", a[1]); show("f64-negzero-b", b[1]); show("f64-negzero-h", h.a[1]);
  // NaN
  a[2] = NaN; b[2] = 0 / 0; h.a[2] = Math.sqrt(-1); show("nan", [a[2], b[2], h.a[2]].map(x => Number.isNaN(x)).join(","));
  // string key "-0" is a canonical numeric string: no-op; numeric -0 key is index 0
  a[3] = 1; (a as any)["-0"] = 9; show("str-neg0", a[3] + "," + a[0]); (a as any)[-0] = 11; show("num-neg0", a[0]);
  // string value converts
  (b as any)[3] = "12.5"; show("str-val", b[3]);
  // out-of-range reads: undefined
  show("oob-read", String((a as any)[4]) + String((b as any)[-1]) + String((h.a as any)[99]));
}
function intCases(): void {
  const i = new Int32Array(2); const u = new Uint32Array(2); const u8 = new Uint8Array(2); const c = new Uint8ClampedArray(6);
  i[0] = 4294967296 + 5; i[1] = -0; show("i32-wrap", i[0]); show("i32-negzero", i[1]);
  u[0] = -1; u[1] = 2.9; show("u32", u[0] + "," + u[1]);
  u8[0] = 257; u8[1] = -1.5; show("u8", u8[0] + "," + u8[1]);
  c[0] = 2.5; c[1] = 3.5; c[2] = -1; c[3] = 300; c[4] = NaN; c[5] = 0.5000001; show("clamped", Array.from(c).join(","));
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
}
function resizableCases(): void {
  const buf = new (ArrayBuffer as any)(32, { maxByteLength: 64 }); const t = new Float64Array(buf);
  t[3] = 1; buf.resize(16); t[3] = 2; show("rs-len", t.length); show("rs-read", String(t[3])); buf.resize(64); show("rs-grow", t.length + "," + t[3]);
}
function viewCases(): void {
  const base = new Float64Array(6);
  let v: Float64Array | null = null;
  if (base.length) v = base.subarray(2, 5);
  if (v === null) return;
  for (let j = 0; j < 4; j++) (v as any)[j] = j + 0.5;
  show("sub-len", v.length); show("sub-base", Array.from(base).join(","));
  conv = 0; (v as any)[7] = vo; (v as any)[0] = vo; show("sub-conv", conv + "," + v[0] + "," + base[2]);
  let s = 0; for (let j = 0; j < 4; j++) s += (v as any)[j] === undefined ? 100 : (v as any)[j]; show("sub-read", s);
}
function trackingCases(): void {
  const buf = new (ArrayBuffer as any)(32, { maxByteLength: 64 });
  let t: Float64Array | null = null;
  if (buf.byteLength) t = new Float64Array(buf);
  if (t === null) return;
  for (let j = 0; j < 4; j++) (t as any)[j] = j * 2;
  const shrink = { valueOf(): number { buf.resize(8); return 5; } };
  (t as any)[2] = shrink; show("tr-shrink", t.length + "," + String(t[2]) + "," + t[0]);
  const grow = { valueOf(): number { buf.resize(40); return 6; } };
  (t as any)[4] = grow; show("tr-grow", t.length + "," + t[4] + "," + String(t[1]));
  const off = new Float64Array(buf, 16); buf.resize(8); (off as any)[0] = 1; show("tr-oob", off.length + "," + String(off[0]));
}
function sharedCases(): void {
  const sab = new SharedArrayBuffer(32);
  let s: Float64Array | null = null; let w: Int32Array | null = null;
  if (sab.byteLength) { s = new Float64Array(sab); w = new Int32Array(sab, 8, 2); }
  if (s === null || w === null) return;
  for (let j = 0; j < 4; j++) (s as any)[j] = j + 0.25;
  (w as any)[0] = 4294967296 + 7; (w as any)[5] = 1; conv = 0; (w as any)[1] = vo;
  show("sab", Array.from(s).map(x => x.toFixed(3)).join(",") + "|" + w[0] + "," + w[1] + "," + conv + "," + String((w as any)[2]));
}
function bigintCases(): void {
  const a = new BigInt64Array(2); let b: BigInt64Array | null = null; if (a.length) b = a;
  if (b === null) return;
  (b as any)[0] = 5n; (b as any)[1] = { valueOf(): bigint { return -3n; } };
  let threw = "no"; try { (b as any)[0] = 1; } catch (e) { threw = (e as Error).constructor.name; }
  show("bigint", String(b[0]) + "," + String(b[1]) + "," + threw);
}
f64Cases(); intCases(); detachCases(); resizableCases(); viewCases(); trackingCases(); sharedCases(); bigintCases();
