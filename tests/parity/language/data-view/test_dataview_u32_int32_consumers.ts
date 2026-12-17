// An integer DataView read feeding a ToInt32 / ToUint32 consumer: the
// consumer sees the element's bits (u32 -> int32 wraps), on the inline path
// and on the runtime path (an out-of-range or NaN offset, a detached view).
const ab = new ArrayBuffer(32);
const dv = new DataView(ab);
dv.setUint32(0, 0xffffffff, true);
dv.setUint32(4, 0x80000000, true);
dv.setUint32(8, 0x7fffffff, true);
dv.setUint32(12, 0x12345678, true);
dv.setInt32(16, -2, true);
dv.setUint16(20, 0xfffe, true);
dv.setInt16(22, -3, true);
dv.setUint8(24, 0xff);
dv.setInt8(25, -128);
function mix(v: DataView, p: number): string {
  const h = v.getUint32(p, true);
  const s = v.getInt32(p, true);
  return [h, s, Math.imul(h, 0x9e3779b1), h | 0, h & 0xffffff, h ^ 0x5a5a5a5a, h << 3, h >> 5, h >>> 7,
    Math.imul(v.getUint32(p, false), 3), (v.getUint32(p, true) | 0) + 1, h + 1, h * 2].join(" ");
}
function narrow(v: DataView): string {
  return [v.getUint16(20, true), v.getInt16(22, true), v.getUint8(24), v.getInt8(25),
    v.getUint16(20, true) << 16, v.getInt16(22, true) | 0, Math.imul(v.getUint8(24), v.getInt8(25)),
    v.getInt32(16, true) >>> 0].join(" ");
}
function loop(v: DataView, n: number): number {
  let acc = 0;
  for (let p = 0; p + 4 <= n; p++) acc = (acc ^ Math.imul(v.getUint32(p, true), 0x85ebca6b)) | 0;
  return acc;
}
function tryRead(v: DataView, p: number): string {
  try { const h = v.getUint32(p, true); return String(Math.imul(h, 5)) + "/" + String(h | 0) + "/" + String(h); }
  catch (e) { return (e as Error).constructor.name; }
}
for (const p of [0, 4, 8, 12, 16]) console.log(p, mix(dv, p));
console.log(narrow(dv));
console.log(loop(dv, 32));
console.log(tryRead(dv, NaN), tryRead(dv, 0.5), tryRead(dv, 29), tryRead(dv, -1), tryRead(dv, 2 ** 31));
const ab2 = new ArrayBuffer(8);
const dv2 = new DataView(ab2);
dv2.setUint32(0, 0xdeadbeef, true);
console.log(tryRead(dv2, 0), loop(dv2, 8));
ab2.transfer();
console.log(tryRead(dv2, 0));
