// Regression tests: well-known-symbol methods on class *expressions*.
const H: any = class { static [Symbol.hasInstance](v: any) { return v === 7; } };
console.log(7 instanceof H);
console.log(8 instanceof H);
