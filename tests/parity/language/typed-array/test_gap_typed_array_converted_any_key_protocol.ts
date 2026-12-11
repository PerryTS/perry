// Rule R-B1-CONV, its watch: when the program installs code that ToPrimitive
// runs on an ArrayBuffer (a `valueOf` that wraps `this` in a new view and
// writes through it, a `@@toPrimitive`, a `@@toStringTag` getter), a numeric
// operator on `plane["buffer"]` runs it with the viewed buffer, so the
// array's bytes change under the operator. The array must then keep the
// path that sees those writes: every result must equal node's.

const plane = new Uint8Array(16);
for (let i = 0; i < plane.length; i++) {
  plane[i] = i;
}
const keys: any[] = JSON.parse('["buffer", 3, "length", "byteOffset"]');

let calls = 0;
const savedValueOf = Object.prototype.valueOf;
Object.prototype.valueOf = function (this: any) {
  if (this instanceof ArrayBuffer) {
    calls++;
    new Uint8Array(this)[0] = 100 + calls;
  }
  return savedValueOf.call(this);
};

function read(k: any): number {
  return plane[k] | 0;
}
for (const k of keys) {
  console.log("read", k, read(k), plane[0]);
}
Object.prototype.valueOf = savedValueOf;

(ArrayBuffer.prototype as any)[Symbol.toPrimitive] = function (this: ArrayBuffer, hint: string) {
  new Uint8Array(this)[1] = 200;
  return hint === "number" ? 5 : "five";
};
for (const k of keys) {
  console.log("prim", k, plane[k] * 2, plane[k] + 1, plane[1]);
}
delete (ArrayBuffer.prototype as any)[Symbol.toPrimitive];

Object.defineProperty(ArrayBuffer.prototype, Symbol.toStringTag, {
  configurable: true,
  get(this: ArrayBuffer) {
    new Uint8Array(this)[2] = 77;
    return "Tagged";
  },
});
for (const k of keys) {
  console.log("tag", k, plane[k] + "", plane[k] < 4, plane[2]);
}
console.log("calls", calls, Array.from(plane).join(","));
