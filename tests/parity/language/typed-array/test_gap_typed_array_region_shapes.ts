// Typed-array loops in a plain-JS module, imported from TS: every element
// kind, `<=` and Math.min/Math.max bounds, negative/NaN/fractional starts and
// bounds, `?:` bodies, out-of-bounds reads and stores, ToNumber side effects
// of stored values, a detached buffer and a length-tracking view over a
// resizable buffer. Output must equal node's.
import {
  storeLe,
  storeBig,
  mark,
  reduceLe,
  pastEnd,
  minMaxEdges,
  selectArms,
} from "./fixtures/ta_region_shapes.js";

console.log("plain", storeLe(2, 5, 7));
console.log("wrap", storeLe(0, 3, 300.75));
console.log("negative", storeLe(-3, 1, -1));
console.log("fraction", storeLe(10, 12.5, 2.5));
console.log("half-start", storeLe(1.5, 6, 9));
console.log("nan-start", storeLe(NaN, 6, 9));
console.log("nan-value", storeLe(13, 20, NaN));
console.log("huge", storeLe(14, 2 ** 40, 1e10));
console.log("tiny", storeLe(6, 6, -0));
console.log("float", storeLe(7, 8, 0.1));

const calls: string[] = [];
const counted = {
  n: 0,
  valueOf() {
    this.n++;
    calls.push("v" + this.n);
    return this.n * 3;
  },
};
console.log("valueOf", storeLe(8, 9, counted), calls.join(" "));

try {
  storeBig(0, 2, 1);
} catch (e) {
  console.log("bigint-number", (e as Error).name);
}
console.log("bigint", storeBig(0, 2, 2n ** 63n + 5n));
console.log("bigint-neg", storeBig(3, 3, -1n));

console.log("mark", mark([0, 3, 2, 6, 9, 100, -4, 1], 2));
console.log("mark-pict", mark([1, 4, 12, 20], 4));
console.log("mark-astral", mark([65536, 70000], 3));

console.log("reduce", reduceLe(0, 15), reduceLe(-2, 3), reduceLe(5, -1), reduceLe(NaN, 3));
console.log("past-end", pastEnd(10, 20), pastEnd(-2, 2));
console.log("minmax", minMaxEdges(NaN, 5), minMaxEdges(-0, 3), minMaxEdges(4, 9.5), minMaxEdges(20, 3));
console.log("select", selectArms(3), selectArms(-3), selectArms(0));

// A detached buffer: the view's length is 0, reads give undefined, stores
// are ignored.
function fillTo(t: Uint8Array, n: number, v: number): string {
  for (let p = 0; p <= Math.min(n, 7); p++) t[p] = v;
  let s = 0;
  for (let p = 0; p <= Math.min(n, 7); p++) s = (s + (t[p] | 0)) | 0;
  return t.length + ":" + s + ":" + String(t[0]);
}
const owned = new Uint8Array(8);
console.log("before-detach", fillTo(owned, 7, 3));
if (typeof structuredClone === "function") {
  const moved = structuredClone(owned.buffer, { transfer: [owned.buffer] });
  console.log("detached", fillTo(owned, 7, 4), moved.byteLength, owned.byteLength);
}

// A length-tracking view over a resizable buffer: its length follows the
// buffer between loops.
const rab = new ArrayBuffer(4, { maxByteLength: 16 });
const tracking = new Uint8Array(rab);
console.log("rab4", fillTo(tracking, 7, 5), tracking.length);
rab.resize(12);
console.log("rab12", fillTo(tracking, 7, 6), tracking.length);
rab.resize(2);
console.log("rab2", fillTo(tracking, 7, 7), tracking.length);

// A subclass instance is not an intrinsic owner birth.
class Bytes extends Uint8Array {}
const sub = new Bytes(8);
console.log("subclass", fillTo(sub, 5, 8), sub instanceof Bytes);
