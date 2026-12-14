// A frozen %TypedArray%.prototype still holds the builtin `subarray`: every
// call answers as before.
const TA = Object.getPrototypeOf(Int32Array.prototype);
const i = new Int32Array([1, 2, 3, 4]);
const f = new Float64Array([1.5, 2.5, 3.5]);
console.log(i.subarray(1).join(","), f.subarray(1).join(","));
Object.freeze(TA);
console.log(Object.isFrozen(TA), i.subarray(2).join(","), f.subarray(2).join(","));
console.log(i.subarray(1).join(","), f.subarray(0).length, new Uint16Array([7, 8]).subarray(1).join(","));
console.log(Object.getOwnPropertyDescriptor(TA, "subarray")!.writable, typeof TA.subarray);
