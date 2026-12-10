// Regression test for #5126: a named function expression could not reference its own name from
// inside its body — a recursive self-call threw `ReferenceError: f is not defined`.
const mul = 3;
const step = function step(n: number): number { return n <= 0 ? 0 : mul + step(n - 1); };
console.log(step(4));
const gen = function* g(n: number): Generator<number> { if (n > 0) { yield n; yield* g(n - 1); } };
console.log([...gen(3)].join(","));
console.log((function fac(n: number): number { return n <= 1 ? 1 : n * fac(n - 1); })(6));
