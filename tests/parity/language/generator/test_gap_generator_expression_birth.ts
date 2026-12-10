// A generator function EXPRESSION is born with the own slots its info names
// (prototype + original prototype): its instances take the original
// prototype and run (GENSEGV1: the birth reserved one slot, the info two).
const anon = function* (): Generator<number> { yield 7; };
console.log(String(anon().next().value));
const named = function* gen(): Generator<number> { yield 8; };
console.log(String(named().next().value), named.name);
const mk = () => function* (): Generator<number> { yield 9; };
console.log(String(mk()().next().value));
function outer(): () => Generator<number> {
  function* inner(): Generator<number> { yield 10; }
  return inner;
}
console.log(String(outer()().next().value));
const it = anon();
console.log(Object.getPrototypeOf(it) === anon.prototype, typeof Object.getPrototypeOf(anon.prototype).next);
console.log(Object.prototype.hasOwnProperty.call(anon, "prototype"), "prototype" in anon);
(anon as any).prototype = { z: 3 };
const it2 = anon();
console.log(Object.getPrototypeOf(it) !== anon.prototype, Object.getPrototypeOf(it2).z === 3);
const spread = [...(function* () { yield 1; yield 2; yield 3; })()];
console.log(spread.join(","));
