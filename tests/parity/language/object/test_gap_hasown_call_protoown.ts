// @ts-nocheck
// hasOwnProperty.call sites whose receiver is another Object.prototype own-check builtin
// (propertyIsEnumerable, isPrototypeOf): only the exact-callee proof keeps them off the has-own entry.
const a = [1, 2];
const o = { x: 1 };
const P = Object.prototype;
console.log(Object.prototype.propertyIsEnumerable.call(a, "length"));
console.log(Object.prototype.propertyIsEnumerable.call(a, "0"));
console.log(Object.prototype.isPrototypeOf.call(o, "x"));
console.log(Object.prototype.isPrototypeOf.call(P, o));
console.log(Object.prototype.hasOwnProperty.call(a, "length"));
console.log(Object.prototype.hasOwnProperty.call(o, "x"));
