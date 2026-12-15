// A typed array made in another realm: its `subarray` reads that realm's
// chain, and the result is a view of the same kind there.
import * as vm from "vm";
const r = vm.runInNewContext("new Int32Array([1, 2, 3, 4])") as Int32Array;
const s = r.subarray(1);
console.log(s.join(","), s.length, s[0] + s[2]);
console.log(Object.getPrototypeOf(s) === Object.getPrototypeOf(r));
const Other = vm.runInNewContext("Float64Array") as Float64ArrayConstructor;
const o = new Other([5, 6, 7]);
console.log(o.subarray(1).join(","), o.subarray(2).length);
const local = new Int32Array([9, 10]);
console.log(local.subarray(1).join(","), local.subarray(1) instanceof Int32Array);
