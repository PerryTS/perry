// Regression test for #5128: a user-defined class with a generator `*[Symbol.iterator]()` method
// was not recognized as iterable — spreading it (`[...x]`), `Math.max(...x)`, `Array.from(x)`,
// destructuring, and a manual `x[Symbol.iterator]()` all threw `TypeError: value is not iterable`.
const Range = class {
  lo: number; hi: number;
  constructor(lo: number, hi: number) { this.lo = lo; this.hi = hi; }
  *[Symbol.iterator]() { for (let i = this.lo; i <= this.hi; i++) yield i; }
};
console.log([...new Range(1, 5)].join(","));    // spread
console.log(Math.max(...new Range(1, 5)));       // Math.max spread
let s = 0; for (const x of new Range(1, 5)) s += x; console.log(s); // for-of
const r = new Range(1, 3);
console.log([...r].join(","));                   // spread via variable
const [a, b, c] = new Range(10, 12); console.log(a, b, c); // destructuring
console.log(Array.from(new Range(1, 4)).join(",")); // Array.from
const it = new Range(7, 8)[Symbol.iterator]();   // manual iterator
console.log(it.next().value, it.next().value, it.next().done);
// anonymous class expression spread directly
console.log([...new (class { *[Symbol.iterator]() { yield 7; yield 8; } })()].join(","));
