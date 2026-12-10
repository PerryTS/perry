// Regression test for #5128: a user-defined class with a generator `*[Symbol.iterator]()` method
// was not recognized as iterable — spreading it (`[...x]`), `Math.max(...x)`, `Array.from(x)`,
// destructuring, and a manual `x[Symbol.iterator]()` all threw `TypeError: value is not iterable`.
class Wrap { data = [9, 8, 7]; [Symbol.iterator]() { return this.data[Symbol.iterator](); } }
console.log([...new Wrap()].join(","));
console.log([...[1, 2, 3], ...[4, 5]].join(","));
console.log([..."abc"].join("-"));
