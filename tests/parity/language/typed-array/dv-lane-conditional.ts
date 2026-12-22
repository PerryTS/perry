// R-DV-LANE (b): ToInt32 distributes over `?:` under `& | ^ << >> >>>`.
// Arms: a Number local (2^32 + 5, NaN, -0, a fraction, +-Infinity), a
// DataView read, `undefined` from an out-of-range typed-array read, a nested
// conditional. Under `+` the conditional keeps its Number. A test with a side
// effect runs once, before the other operand.
const buf = new ArrayBuffer(32);
const bytes = new Uint8Array(buf);
const view = new DataView(buf);
for (let i = 0; i < 32; i++) bytes[i] = (i * 73 + 0xc5) & 0xff;
view.setUint32(8, 0xffffffff); view.setUint32(12, 0x80000000); view.setUint32(16, 0x7fffffff);
const i32s = new Int32Array([5, -7, 0x7fffffff, -0x80000000]);

function xor(v: DataView, len: number, first: number, p: number, c: number): number {
  return (len === 0 ? first : v.getUint32(p, true)) ^ v.getUint32(c, true);
}
function xorR(v: DataView, len: number, first: number, p: number, c: number): number {
  return v.getUint32(c) ^ (len !== 0 ? v.getUint32(p) : first);
}
function ops(v: DataView, k: number, f: number, p: number): number[] {
  return [(k > 0 ? f : v.getInt32(p)) | v.getUint8(p), (k > 0 ? f : v.getUint16(p, true)) & 0xffff,
    (k > 0 ? v.getInt8(p) : f) << 3, (k > 0 ? v.getUint32(p) : f) >> 1, (k > 0 ? v.getUint32(p) : f) >>> 1,
    (k > 0 ? f : v.getUint32(p)) | 0, 1 << (k > 0 ? f : v.getUint8(p)), (k > 0 ? f : v.getUint32(p)) >>> 0];
}
function plus(v: DataView, k: number, f: number, p: number): number[] {
  return [(k > 0 ? f : v.getUint32(p)) + 1, (k > 0 ? f : v.getUint32(p)) * 2, (k > 0 ? f : v.getUint32(p)) - v.getUint32(p),
    -(k > 0 ? f : v.getUint32(p)), (k > 0 ? f : v.getInt32(p)) / 2];
}
function oob(v: DataView, ta: Int32Array, u8: Uint8Array, k: number, i: number, p: number): number[] {
  return [(k > 0 ? ta[i] : v.getUint32(p)) ^ 1, (k > 0 ? u8[i] : v.getInt16(p)) | 0x100, (k > 0 ? v.getUint8(p) : ta[i]) << 4,
    (k > 0 ? ta[i] : v.getUint32(p)) + 1, (k === 0 ? ta[i] : k === 1 ? u8[i] : v.getUint32(p)) ^ v.getUint32(p)];
}
function nested(v: DataView, a: number, b: number, f: number, p: number): number {
  return (a > 0 ? (b > 0 ? f : v.getUint32(p)) : (b > 0 ? v.getInt8(p) : -f)) ^ (a < b ? v.getUint16(p) : f);
}
let calls = 0;
const log: string[] = [];
function tick(x: number): number { calls++; log.push("t" + x); return x; }
function effect(v: DataView, f: number, p: number): number {
  return (tick(1) > 0 ? f : v.getUint32(p)) ^ (tick(0) > 0 ? f : v.getUint32(p + 4)) ^ tick(2);
}
function assign(v: DataView, f: number, p: number): number {
  let k = 0;
  const r = ((k = k + 1) > 0 ? f : v.getUint32(p)) ^ ((k = k + 2) > 5 ? f : v.getUint32(p));
  return r + k * 1000003;
}

const locals = [2 ** 32 + 5, NaN, -0, 0, 1.75, -1.75, Infinity, -Infinity, 2 ** 31, -(2 ** 31) - 1, 2 ** 53, 4294967295, -4294967296.5, 1e300];
const show = (xs: number[]): string => xs.map((x) => (Object.is(x, -0) ? "-0" : String(x))).join(",");
for (const f of locals) {
  const out: number[] = [];
  for (const len of [0, 1]) for (const p of [0, 8, 12, 16]) out.push(xor(view, len, f, p, 8), xorR(view, len, f, p, 12));
  console.log(String(f), show(out));
  console.log(" ops", show(ops(view, 1, f, 8)), show(ops(view, 0, f, 12)), show(ops(view, 0, f, 3)));
  console.log(" plus", show(plus(view, 1, f, 8)), show(plus(view, 0, f, 12)));
  console.log(" nested", nested(view, 1, 1, f, 8), nested(view, 1, 0, f, 8), nested(view, 0, 1, f, 12), nested(view, 0, 0, f, 16));
  console.log(" effect", effect(view, f, 8), assign(view, f, 12));
}
for (const i of [0, 1, 3, 4, 99, -1, 1.5]) {
  console.log("oob", i, show(oob(view, i32s, bytes, 1, i, 8)), show(oob(view, i32s, bytes, 0, i, 12)), show(oob(view, i32s, bytes, 2, i, 16)));
}
console.log(calls, log.slice(0, 6).join(""));
