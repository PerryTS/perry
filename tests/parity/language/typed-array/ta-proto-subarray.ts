// `subarray` at a site the compiler knows is a typed array reads Get through
// the prototype chain: an own `subarray` on the kind prototype shadows
// %TypedArray%.prototype.subarray, and a replaced
// %TypedArray%.prototype.subarray is the one called.
const a = new Int32Array([1, 2, 3, 4]);
const b = new Float64Array([5, 6, 7]);
console.log(a.subarray(1).join(","), b.subarray(1).join(","));
const TA = Object.getPrototypeOf(Int32Array.prototype);
const builtin = TA.subarray;
(Int32Array.prototype as any).subarray = function (this: Int32Array, s: number) {
  return "kind " + s + " " + this.length;
};
console.log(a.subarray(1), b.subarray(1).join(","));
delete (Int32Array.prototype as any).subarray;
console.log(a.subarray(2).join(","));
TA.subarray = function (this: any, s: number) {
  return "replaced " + s + " " + this.length;
};
console.log(a.subarray(1), b.subarray(0));
TA.subarray = builtin;
console.log(a.subarray(3).join(","), b.subarray(2).join(","));
// An earlier key of %TypedArray%.prototype deleted: the builtin still answers.
delete TA.entries;
console.log(a.subarray(1).join(","), typeof (a as any).entries);
