// Regression test for #5126: a named function expression could not reference its own name from
// inside its body — a recursive self-call threw `ReferenceError: f is not defined`.
const fact = function f(n: number): number { return n <= 1 ? 1 : n * f(n - 1); };
console.log(fact(5));
const fib = function fb(n: number): number { return n < 2 ? n : fb(n - 1) + fb(n - 2); };
console.log(fib(10));
const dbl = function named(x: number) { return x * 2; };
console.log(dbl(21), dbl.name);
