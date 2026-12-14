// A kind prototype relinked off %TypedArray%.prototype: the `subarray` call
// reads its new chain (an object with its own `subarray`, one without, then
// the original link back).
const i = new Int32Array([1, 2, 3, 4]);
const f = new Float64Array([5, 6, 7]);
console.log(i.subarray(1).join(","), f.subarray(1).join(","));
const TA = Object.getPrototypeOf(Int32Array.prototype);
const X = {
  subarray(this: any, s: number) {
    return "X " + s + " " + this.length;
  },
};
Object.setPrototypeOf(Int32Array.prototype, X);
console.log(i.subarray(2), f.subarray(2).join(","));
Object.setPrototypeOf(Int32Array.prototype, {});
try {
  console.log(i.subarray(1));
} catch (e) {
  console.log("threw", (e as Error).constructor.name);
}
Object.setPrototypeOf(Int32Array.prototype, TA);
console.log(i.subarray(3).join(","), f.subarray(0).join(","), Object.getPrototypeOf(Int32Array.prototype) === TA);
