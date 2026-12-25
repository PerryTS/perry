// Recursion that never ends throws a RangeError, also where the call is the
// last thing a function does.
function outcome(name: string, run: () => unknown) {
  try {
    console.log(name, "returned", run());
  } catch (e: any) {
    console.log(name, e instanceof RangeError, e.name);
  }
}

let depth = 0;
function statement() { depth++; statement(); }
function returned(): number { depth++; return returned(); }
function ping(): number { depth++; return pong(); }
function pong(): number { depth++; return ping(); }
const arrow = (): number => arrow();
function counted(n: number): number { return counted(n + 1); }
function never(n: number): number { return n === -1 ? 0 : never(n + 1); }
class Node_ { depth = 0; visit(): number { this.depth++; return this.visit(); } }
const table = { run(): number { return table.run(); } };

outcome("statement", statement);
console.log(depth > 1000);
outcome("returned", returned);
outcome("mutual", ping);
outcome("arrow", arrow);
outcome("counted", () => counted(0));
outcome("never", () => never(0));
outcome("method", () => new Node_().visit());
outcome("object", () => table.run());

// Recursion that ends is not affected.
function gcd(a: number, b: number): number { return b === 0 ? a : gcd(b, a % b); }
function sum(n: number, acc: number): number { return n === 0 ? acc : sum(n - 1, acc + n); }
function even(n: number): boolean { return n === 0 ? true : odd(n - 1); }
function odd(n: number): boolean { return n === 0 ? false : even(n - 1); }
outcome("gcd", () => gcd(1071, 462));
outcome("sum", () => sum(1000, 0));
outcome("even", () => even(1001));
outcome("again", statement);
