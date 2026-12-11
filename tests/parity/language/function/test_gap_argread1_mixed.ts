// ARGREAD1 witness SF2: `g` receives an arguments object, an Array, a Number, an array-like object
// and a string, so the facts do not pick the arguments arm for its parameter. Built with the pick
// forced on (sabotage SF2), every non-arguments receiver must still read correctly: the birth-word
// guard, not the fact, carries correctness.
function g(a: any): string {
  return [a.length, a[0], a[1], a[3]].map((v) => String(v)).join("|");
}
function f(x: any, y: any) { return g(arguments); }
console.log(f(1, 2));
console.log(g([5, 6]));
console.log(g(3));
console.log(g({ length: 2, 1: 4 }));
console.log(g("str"));
console.log(g(new Int32Array([7, 8, 9, 10])));
class Sub extends Array<any> {}
const sub = new Sub();
sub.push("s0", "s1");
console.log(g(sub));
console.log(f("a", "b"));
