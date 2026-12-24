// Callback methods on imported bindings bind `thisArg` as the callback's
// `this`, and map/filter on an imported typed array build its own kind.

import { arr, nums, ta, anyArr } from "./fixtures/this_arg_bindings.ts";

const t = { k: 10, lim: 3 };
function add(this: any, v: any) { return Number(v) + this.k; }
function below(this: any, v: any) { return Number(v) < this.lim; }
function log(this: any, v: any, i: number) { console.log("forEach", i, v, this === t); }

for (const [name, xs] of [["arr", arr], ["nums", nums], ["ta", ta], ["anyArr", anyArr]] as [string, any][]) {
  console.log(name);
  console.log(" map", xs.map(add, t).join(), Object.prototype.toString.call(xs.map(add, t)));
  console.log(" filter", xs.filter(below, t).join());
  console.log(" find", xs.find(below, t), xs.findIndex(below, t));
  console.log(" findLast", xs.findLast(below, t), xs.findLastIndex(below, t));
  console.log(" some/every", xs.some(below, t), xs.every(below, t));
}

console.log(arr.map(add, t).join());
console.log(arr.filter(below, t).join());
arr.forEach(log, t);
console.log(arr.find(below, t), arr.findIndex(below, t));
console.log(arr.findLast(below, t), arr.findLastIndex(below, t));
console.log(arr.some(below, t), arr.every(below, t));
console.log(arr.flatMap(function (this: any, v) { return [v, this.k]; }, t).join());

console.log(nums.map(add, t).join(), nums.findLast(below, t));
nums.forEach(log, t);

const m = ta.map(add, t);
console.log(Object.prototype.toString.call(m), m.join());
const f = ta.filter(below, t);
console.log(Object.prototype.toString.call(f), f.join());
ta.forEach(log, t);
console.log(ta.findLast(below, t), ta.findLastIndex(below, t));

console.log(anyArr.map(add, t).join());
anyArr.forEach(log, t);
