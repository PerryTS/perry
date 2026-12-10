// Regression tests: well-known-symbol methods on class *expressions*.
const T: any = class { get [Symbol.toStringTag]() { return "Custom"; } };
console.log(Object.prototype.toString.call(new T()));
