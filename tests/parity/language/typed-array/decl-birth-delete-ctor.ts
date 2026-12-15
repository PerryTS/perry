// `constructor` deleted from a kind prototype: `subarray` is still the
// builtin, found on %TypedArray%.prototype; its species lookup then reads the
// inherited %TypedArray% constructor.
const i = new Int32Array([1, 2, 3, 4]);
const u = new Uint8Array([9, 8, 7]);
console.log(i.subarray(1).join(","), u.subarray(1).join(","));
delete (Int32Array.prototype as any).constructor;
console.log(Object.getOwnPropertyNames(Int32Array.prototype).join(","));
try {
  console.log(i.subarray(1).join(","));
} catch (e) {
  console.log("threw", (e as Error).constructor.name);
}
console.log(u.subarray(2).join(","), new Float32Array([1.5, 2.5]).subarray(1).join(","));
(Int32Array.prototype as any).constructor = Int32Array;
console.log(i.subarray(2).join(","), i.subarray(2) instanceof Int32Array);
