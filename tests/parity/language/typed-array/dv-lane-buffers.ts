// R-DV-LANE over buffers the inline arm refuses (shared, resizable,
// length-tracking, a view with a byte offset): the same values, and after a
// shrink the read past the end throws RangeError.
function word(v: DataView, a: number, b: number): number { return v.getUint32(a, true) ^ v.getUint32(b, false); }
function mixed(v: DataView, a: number, f: number, k: number): number {
  return ((k > 0 ? f : v.getInt16(a)) ^ v.getUint8(a + 1)) + (v.getInt32(a) >>> 3) + (v.getUint16(a, true) << 9);
}
function tryIt(name: string, f: () => number): void {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e instanceof RangeError ? "RangeError" : e instanceof TypeError ? "TypeError" : "other"); }
}
function fill(v: DataView): void { for (let i = 0; i < v.byteLength; i++) v.setUint8(i, (i * 151 + 0x8d) & 0xff); }

const plain = new DataView(new ArrayBuffer(24), 4, 16);
fill(plain);
const shared = new DataView(new SharedArrayBuffer(16));
fill(shared);
const resizable = new ArrayBuffer(16, { maxByteLength: 64 });
const fixedOnResizable = new DataView(resizable, 0, 16);
const tracking = new DataView(resizable, 4);
fill(fixedOnResizable);
for (const [name, v] of [["plain", plain], ["shared", shared], ["fixed", fixedOnResizable], ["tracking", tracking]] as [string, DataView][]) {
  tryIt(name + " word", () => word(v, 0, 4));
  tryIt(name + " word end", () => word(v, 8, 12));
  tryIt(name + " mixed", () => mixed(v, 6, 2 ** 32 + 5.5, 0) + mixed(v, 6, 2 ** 32 + 5.5, 1));
}
let sum = 0;
for (let round = 0; round < 3; round++) for (let i = 0; i + 8 <= 16; i++) sum = (sum + word(shared, i, i + 4) + word(fixedOnResizable, i, i + 4)) | 0;
console.log("sum", sum);
resizable.resize(12);
tryIt("shrunk fixed", () => word(fixedOnResizable, 0, 4));
tryIt("shrunk tracking in", () => word(tracking, 0, 4));
tryIt("shrunk tracking out", () => word(tracking, 4, 8));
tryIt("shrunk tracking mixed", () => mixed(tracking, 4, 1.5, 1));
resizable.resize(32);
tryIt("grown fixed", () => word(fixedOnResizable, 8, 12));
tryIt("grown tracking", () => word(tracking, 20, 24));
tryIt("grown tracking out", () => word(tracking, 24, 28));
Atomics.store(new Int32Array(shared.buffer), 1, -2);
tryIt("shared after store", () => word(shared, 4, 0));
