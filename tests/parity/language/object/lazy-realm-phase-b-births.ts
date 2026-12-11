// Lazy realm step 2: the families that were born with the realm's second
// phase (Date, the weak families, the typed arrays and buffers, the event and
// abort families, DOMException) are born at their first observation. Each is
// first touched through a different door: an instance, a static, a
// descriptor, `instanceof`, subclassing or a reflective key listing.
const g: any = globalThis;
const names = [
  "Date", "WeakMap", "WeakSet", "WeakRef", "FinalizationRegistry", "Proxy",
  "Uint8Array", "Int8Array", "Uint16Array", "Int16Array", "Uint32Array",
  "Int32Array", "Float32Array", "Float64Array", "Uint8ClampedArray",
  "BigInt64Array", "BigUint64Array", "ArrayBuffer", "SharedArrayBuffer",
  "DataView", "AbortController", "AbortSignal", "Event", "CustomEvent",
  "DOMException",
];
// The global's descriptors first: binding a name births nothing.
for (const n of names) {
  const d = Object.getOwnPropertyDescriptor(g, n)!;
  console.log("desc", n, typeof d.value, d.writable, d.enumerable, d.configurable);
}
// Date: a static is the first observation.
console.log("Date.UTC", Date.UTC(2020, 0, 2));
console.log("Date.length", Date.length, Object.keys(Date).length, "now" in Date);
// WeakMap: an instance.
const k = {};
const wm = new WeakMap();
wm.set(k, 7);
console.log("WeakMap", wm.get(k), wm.has(k), Object.getPrototypeOf(wm) === WeakMap.prototype);
// WeakSet: instanceof on a plain object first.
console.log("WeakSet", ({} as any) instanceof WeakSet, new WeakSet([k]).has(k));
// WeakRef / FinalizationRegistry: their prototypes' own keys.
console.log("WeakRef", Object.getOwnPropertyNames(WeakRef.prototype).join(","));
console.log("FinalizationRegistry", Object.getOwnPropertyNames(FinalizationRegistry.prototype).join(","));
// Proxy: no prototype.
console.log("Proxy", "prototype" in Proxy, typeof Proxy.revocable);
// The typed arrays: the first is reached through a subclass.
class Bytes extends Uint16Array {
  sum() { let s = 0; for (const v of this) s += v; return s; }
}
const b = new Bytes([1, 2, 3]);
console.log("Bytes", b.sum(), b instanceof Uint16Array, b.length);
const TA = Object.getPrototypeOf(Int8Array);
console.log("TypedArray", TA.name, Object.getPrototypeOf(Float64Array) === TA);
console.log("TA toString", TA.prototype.toString === Array.prototype.toString);
console.log("BPE", Int16Array.BYTES_PER_ELEMENT, Float32Array.prototype.BYTES_PER_ELEMENT);
console.log("from", Array.from(Uint8ClampedArray.from([300, -5, 1.5])).join(","));
console.log("u32", new Uint32Array([1, 2, 3]).map((x) => x * 2).join(","));
console.log("big", new BigInt64Array([1n, -2n]).join(","), BigUint64Array.of(5n)[0]);
console.log("i8 i32", Int8Array.of(-1, 200)[1], new Int32Array(2).fill(9).join(","));
// Buffers and DataView.
const ab = new ArrayBuffer(8);
const dv = new DataView(ab);
dv.setUint16(0, 0x1234);
console.log("DataView", dv.getUint8(0), dv.getUint8(1), ab.byteLength, ArrayBuffer.isView(dv));
console.log("SAB", typeof SharedArrayBuffer, new SharedArrayBuffer(4).byteLength);
console.log("u8 base64", typeof (Uint8Array.prototype as any).toBase64);
// Events and abort.
const ce = new CustomEvent("x", { detail: 5 });
console.log("CustomEvent", ce.type, ce.detail, ce instanceof Event);
const ac = new AbortController();
let fired = "";
ac.signal.addEventListener("abort", (e) => { fired = e.type; });
ac.abort();
console.log("abort", ac.signal.aborted, fired, ac.signal instanceof EventTarget);
const ex = new DOMException("m", "NotFoundError");
console.log("DOMException", ex.name, ex.code, ex instanceof Error, Object.getPrototypeOf(DOMException.prototype) === Error.prototype);
console.log("Event keys", Object.getOwnPropertyNames(Event.prototype).length > 5);
// Dates last: an instance's method.
const d = new Date(Date.UTC(2021, 5, 15, 12));
console.log("date", d.toISOString(), d.getUTCDay());
console.log("structuredClone", structuredClone(new Uint8Array([4, 5]))[1]);
