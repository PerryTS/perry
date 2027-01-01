// A definition that changes nothing on frozen or sealed arguments succeeds.
(function (..._: any[]) {
  const a: any = arguments; Object.freeze(a);
  console.log(Reflect.defineProperty(a, "0", { value: 1 }), Reflect.defineProperty(a, "0", { value: 2 }));
  console.log(Reflect.defineProperty(a, 0, { value: 1, writable: false, enumerable: true, configurable: false }));
  console.log(Reflect.defineProperty(a, "0", { enumerable: false }), Reflect.defineProperty(a, "0", {}));
  console.log(Reflect.defineProperty(a, "length", { value: 2 }), Reflect.defineProperty(a, "length", { value: 3 }));
  console.log(Reflect.defineProperty(a, "5", { value: 3 }), Object.isFrozen(a), a[0], a.length);
  console.log(Object.getOwnPropertyDescriptor(a, "0"), Object.getOwnPropertyDescriptor(a, "length"));
  console.log(Reflect.defineProperty(a, Symbol.iterator, { value: a[Symbol.iterator] }));
})(1, 2);
(function (x: any, y: any) {
  const a: any = arguments; Object.seal(a);
  console.log(Reflect.defineProperty(a, "0", { value: 1 }), Reflect.defineProperty(a, "0", { value: 5 }), a[0]);
  Object.freeze(a);
  console.log(Reflect.defineProperty(a, "0", { value: 5 }), Reflect.defineProperty(a, "0", { value: 6 }), a[0]);
  try { Object.defineProperty(a, "1", { value: 2 }); console.log("same"); Object.defineProperty(a, "1", { value: 3 }); } catch (e: any) { console.log(e.message); }
})(1, 2);
(function (x: any) {
  "use strict"; const a: any = arguments; Object.freeze(a);
  console.log(Reflect.defineProperty(a, "0", { value: NaN }), Reflect.defineProperty(a, "0", { value: 1 }));
})(NaN);
(function (x: any) {
  const a: any = arguments; Object.preventExtensions(a);
  console.log(Reflect.defineProperty(a, "0", { value: 4 }), Reflect.defineProperty(a, "1", { value: 4 }), a[0]);
})(NaN);
const r: any = Object.freeze([1, 2]);
console.log(Reflect.defineProperty(r, "0", { value: 1 }), Reflect.defineProperty(r, "0", { value: 2 }), Reflect.defineProperty(r, "length", { value: 2 }));
