// @ts-nocheck
// A view taken with subarray: ranges, offsets and shared bytes, and every way
// a program can step in: conversions, constructors, species, detached and
// resizable buffers.

const show = (label, fn) => {
  try {
    const v = fn();
    console.log(label, v.constructor.name, v.length, v.byteOffset, Array.from(v).join(","));
  } catch (error) {
    console.log(label, "throws", error.constructor.name);
  }
};

const base = Uint8Array.from({ length: 12 }, (_, i) => i + 1);
const ranges = [
  [], [3], [3, 9], [-4], [-4, -1], [1.9, 4.9], [-0.5, 2], [NaN, 2], [2, NaN], [9, 3], [50], [0, 50], [-50, 50],
  [Infinity], [-Infinity, Infinity], [undefined, 4], [4, undefined], [null, 4], [4, null], ["2", "5"], [true, 3],
  [{ valueOf: () => 2 }, 6], [2n], [Symbol("s")], [2 ** 32, 2 ** 33], [-(2 ** 32), 2 ** 32 + 1],
];
for (const range of ranges) show(`range ${range.map((r) => (typeof r === "object" && r ? "object" : String(r)))}`, () => base.subarray(...range));

for (const Kind of [Int8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array]) {
  const a = new Kind(new ArrayBuffer(64), 8, 5);
  a[2] = Kind === BigInt64Array ? 7n : 7;
  const v = a.subarray(1, 4), w = v.subarray(1);
  console.log(Kind.name, v.length, v.byteOffset, w.length, w.byteOffset, String(w[0]), v.buffer === a.buffer, w.buffer === a.buffer, v instanceof Kind);
}

// The bytes are the same bytes, in both directions, before and after somebody asks for the buffer.
const plain = new Uint8Array(6);
const first = plain.subarray(2, 5);
first[0] = 42;
plain[3] = 43;
const buffer = plain.buffer;
const second = plain.subarray(2, 5);
second[2] = 44;
console.log(Array.from(plain).join(","), Array.from(first).join(","), first.buffer === buffer, second.buffer === buffer);
let total = 0;
for (let i = 0; i < 20000; i++) total += plain.subarray(i % 6).length;
console.log(total);

// Conversions run in order, and one can change the array.
const order = [];
base.subarray({ valueOf() { order.push("begin"); return 1; } }, { valueOf() { order.push("end"); return 2; } });
console.log(order.join(","));

const fixed = new Uint8Array(new ArrayBuffer(8, { maxByteLength: 16 }), 2, 4);
const tracking = new Uint8Array(fixed.buffer, 2);
const all = tracking.subarray(1), some = tracking.subarray(1, 3), of = fixed.subarray(1);
fixed.buffer.resize(12);
console.log(all.length, some.length, of.length, tracking.subarray(1).length);
fixed.buffer.resize(4);
console.log(all.length, some.length, of.length);
show("shrunk fixed", () => fixed.subarray(0, 1));
show("shrunk fixed, empty", () => fixed.subarray(0, 0));
show("shrunk tracking", () => tracking.subarray(1));
fixed.buffer.resize(1);
show("offset outside, fixed", () => fixed.subarray(0, 0));
show("offset outside, tracking", () => tracking.subarray(0));

const gone = new Uint8Array(8);
structuredClone(gone.buffer, { transfer: [gone.buffer] });
show("detached", () => gone.subarray(0, 0));
const late = new Uint8Array(8);
show("detached by a conversion", () => late.subarray({ valueOf() { structuredClone(late.buffer, { transfer: [late.buffer] }); return 0; } }, 2));

const shared = new Uint8Array(new SharedArrayBuffer(8)).subarray(2, 6);
console.log(shared.buffer instanceof SharedArrayBuffer, shared.length, shared.byteOffset);
const buf = Buffer.from("hello world");
console.log(buf.subarray(6).toString(), Buffer.isBuffer(buf.subarray(1)), Uint8Array.prototype.subarray.call(buf, 0, 5).toString());

class Named extends Uint8Array {}
show("subclass", () => new Named(4).subarray(1));
const own = new Uint8Array(4);
own.subarray = () => new Uint8Array(1);
show("own method", () => own.subarray(1));
const other = new Uint8Array([1, 2, 3, 4]);
other.constructor = { [Symbol.species]: Uint8ClampedArray };
show("own constructor", () => other.subarray(1));
other.constructor = undefined;
show("no constructor", () => other.subarray(1).subarray(1));
other.constructor = 5;
show("constructor is a number", () => other.subarray(1));
other.constructor = { [Symbol.species]: Uint16Array };
show("species of another size", () => other.subarray(2));

const saved = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array), Symbol.species);
Object.defineProperty(Object.getPrototypeOf(Uint8Array), Symbol.species, { configurable: true, get: () => Int8Array });
show("changed species", () => new Uint8Array([200, 201]).subarray(1));
Object.defineProperty(Object.getPrototypeOf(Uint8Array), Symbol.species, saved);
show("species put back", () => new Uint8Array([200, 201]).subarray(1));
Uint16Array.prototype.constructor = { [Symbol.species]: Int16Array };
show("changed prototype", () => new Uint16Array([65535, 65534]).subarray(1));
