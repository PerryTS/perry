// A sloppy assignment cannot shadow a getter. DefineProperty can.
const { inspect, types } = require("node:util");
const a = new Uint8Array([3, 5]);
function show(a) {
  console.log(Object.prototype.toString.call(a), a[Symbol.toStringTag], inspect(a),
    types.isTypedArray(a), types.isUint8Array(a), types.isInt16Array(a),
    Object.hasOwn(a, Symbol.toStringTag));
}
show(a);
a[Symbol.toStringTag] = "Z";
show(a);
Object.defineProperty(a, Symbol.toStringTag, { value: "Z", writable: true });
show(a);
a[Symbol.toStringTag] = "Q";
show(a);

const key = Symbol("sample");
let count = 0;
Object.defineProperty(Uint8Array.prototype, key, {
  set(v) { if (this === a) count += v; }
});
Object.preventExtensions(a);
a[key] = 4;
console.log(count, Object.hasOwn(a, key));
