// Lazy realm step 2 under collection pressure: each step-2 family is first
// observed deep inside an allocating loop, after several minor collections,
// with young operands, and checked again after many more.
let keep: any = null;
let ta: any = null;
let taOk = false;
let viewOk = "";
let weakOk = false;
let dateOk = "";
let evOk = false;
let domOk = false;
for (let i = 0; i < 500000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i === 80000) {
    // A typed array (and %TypedArray%) born with young neighbours.
    ta = new Float64Array([keep.v, 1.5]);
    taOk = Object.getPrototypeOf(Object.getPrototypeOf(ta)) === Object.getPrototypeOf(Int8Array.prototype);
  }
  if (i === 160000) {
    const buf = new ArrayBuffer(4);
    new DataView(buf).setInt16(2, -2);
    viewOk = Array.from(new Uint8Array(buf)).join(",");
  }
  if (i === 240000) {
    const young = { tag: i };
    const wm = new WeakMap([[young, keep]]);
    weakOk = wm.get(young) === keep && !(young instanceof WeakMap);
  }
  if (i === 320000) {
    dateOk = new Date(0).toISOString() + ":" + Object.keys(Date).length;
  }
  if (i === 400000) {
    const e = new CustomEvent("t", { detail: { v: i } });
    evOk = e instanceof Event && e.detail.v === i;
    try {
      throw new DOMException("gone", "AbortError");
    } catch (x) {
      domOk = x instanceof DOMException && x instanceof Error && (x as any).code === 20;
    }
  }
}
console.log("ta", taOk, ta[0], ta[1], ta instanceof Float64Array);
console.log("view", viewOk);
console.log("weak", weakOk);
console.log("date", dateOk);
console.log("event", evOk, domOk);
console.log("toString", Object.getPrototypeOf(Int8Array).prototype.toString === Array.prototype.toString);
console.log("last", keep.v, keep.s);
