// R-UNBORN-CALL: a method call on a fresh typed array whose kind prototype is
// unborn runs the declared %TypedArray%.prototype builtin without birthing the
// chain; every later read of the chain sees the same objects and members.
const a = new Uint32Array(6).fill(7);
a.fill(9, 4);
a.set([1, 2], 1);
console.log(Array.from(a).join(","), a.subarray(2, 4).join(","), a.slice(1, 3).join(","));
const f = new Float64Array(3).fill(1.5);
console.log(f.join(","), f.indexOf(1.5), f.includes(2), f.at(-1));
const b = new BigInt64Array(2).fill(3n);
console.log(b.join(","), b.reverse().length);
const u8 = new Uint8Array(4).fill(255);
console.log(u8.join(","), u8.map((x) => x >> 1).join(","), u8.filter((x) => x > 0).length);
console.log(Object.getPrototypeOf(a) === Uint32Array.prototype);
console.log(a.fill === Uint32Array.prototype.fill, a.fill === Object.getPrototypeOf(Int8Array).prototype.fill);
console.log(Object.prototype.hasOwnProperty.call(Uint32Array.prototype, "fill"));
console.log(Object.getPrototypeOf(Uint32Array.prototype) === Object.getPrototypeOf(Int8Array.prototype));
console.log(Uint32Array.prototype.BYTES_PER_ELEMENT, a.constructor === Uint32Array, a.toString(), String(f));
console.log(Object.prototype.toString.call(a), typeof a[Symbol.iterator]);
