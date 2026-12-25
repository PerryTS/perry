// ECMA-262 10.4.4.6 step 8: the `callee` of a strict function's arguments
// object is an accessor whose getter and setter are %ThrowTypeError%.
function f(_: any): any {
  "use strict";
  return Object.getOwnPropertyDescriptor(arguments, "callee");
}
const d: any = f(1);
const get: any = d.get;
console.log(typeof get, get ? "truthy" : "falsy", get === d.set);
let t: any = 0;
t += get;
console.log(typeof t);
try {
  get();
} catch (e: any) {
  console.log(e.name);
}
