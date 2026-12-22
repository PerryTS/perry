// R-DV-LANE: the read's own checks are unchanged in an integer context. An
// out-of-range or non-index offset throws RangeError before the operator
// runs and before its right operand is evaluated; a detached buffer throws
// TypeError; a null receiver throws TypeError.
const buf = new ArrayBuffer(16);
const view = new DataView(buf, 4, 8);
for (let i = 0; i < 8; i++) view.setUint8(i, 0xf0 + i);
const log: string[] = [];
function mark(x: number): number { log.push("m" + x); return x; }
function word(v: DataView, a: number, b: number): number { return v.getUint32(a, true) ^ v.getUint32(b, true); }
function right(v: DataView, a: number): number { return v.getUint32(a) ^ mark(7); }
function left(v: DataView, a: number): number { return mark(9) ^ v.getUint16(a); }
function cond(v: DataView, k: number, a: number, f: number): number { return (k > 0 ? f : v.getInt32(a)) ^ v.getUint8(0); }
function kinds(v: DataView, a: number): number {
  return (v.getInt8(a) | v.getUint8(a) << 8) ^ (v.getInt16(a) << 1) ^ (v.getUint16(a, true) >>> 1) ^ ~v.getInt32(a) ^ (v.getUint32(a) | 0);
}
function tryIt(name: string, f: () => number): void {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e instanceof RangeError ? "RangeError" : e instanceof TypeError ? "TypeError" : "other", e.constructor === RangeError || e.constructor === TypeError); }
}
for (const a of [0, 4, 5, 8, -1, 1.5, NaN, Infinity, -Infinity, 2 ** 31, 2 ** 32, 2 ** 32 + 4, 2 ** 53, -0, 4294967295]) {
  tryIt("word " + a, () => word(view, a, 0));
  tryIt("word' " + a, () => word(view, 0, a));
  tryIt("right " + a, () => right(view, a));
  tryIt("left " + a, () => left(view, a));
  tryIt("cond0 " + a, () => cond(view, 0, a, 3.5));
  tryIt("cond1 " + a, () => cond(view, 1, a, 3.5));
  tryIt("kinds " + a, () => kinds(view, a));
}
console.log(log.join(""));
// The offset's own conversion (ToIndex) runs its code, once, before the read.
let conversions = 0;
const off: any = { valueOf() { conversions++; return 2; } };
function coerced(v: DataView, a: any): number { return v.getUint16(a) ^ v.getUint16(a, true); }
console.log(coerced(view, off), conversions, coerced(view, "3"), coerced(view, undefined), coerced(view, null), coerced(view, true));
// Detached: every read throws TypeError, in every position.
const gone = new ArrayBuffer(8);
const goneView = new DataView(gone);
goneView.setUint32(0, 0xdeadbeef);
console.log(word(goneView, 0, 4), kinds(goneView, 0));
structuredClone(gone, { transfer: [gone] });
log.length = 0;
tryIt("detached word", () => word(goneView, 0, 4));
tryIt("detached right", () => right(goneView, 0));
tryIt("detached left", () => left(goneView, 0));
tryIt("detached cond0", () => cond(goneView, 0, 0, 1));
tryIt("detached cond1", () => cond(goneView, 1, 0, 1));
tryIt("detached kinds", () => kinds(goneView, 0));
console.log(log.join(""));
// A nullish receiver.
function nullable(v: DataView | null, a: number): number { return v!.getUint32(a) ^ mark(5); }
tryIt("null", () => nullable(null, 0));
tryIt("view", () => nullable(view, 0));
console.log(log.join(""));
