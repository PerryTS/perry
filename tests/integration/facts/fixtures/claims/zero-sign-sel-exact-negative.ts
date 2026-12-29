// `x` receives `-i`, `-0` for i = 0. `Math.min(x, y + 3000000000)` is then
// `-0`, and so is its product, which `Object.is` observes: `Math.min` is a
// zero-sign seed of `x`, so the facts keep `x` a Number. Under
// PERRY_FACTS_SABOTAGE=zerosign the seed is dropped: `x` is I32 by tolerance,
// its slot holds 0 and the product, an exact i64 chain with an integer
// minimum, would answer `false`. The sign witness at the nested `Math.min`
// must report the false claim.
function scaled(x: number, y: number): number {
  return (x | 0) === 7 ? 1 : Math.min(x, y + 3000000000) * 2000;
}
let out = "";
for (let i = 0; i < 3; i++) out += Object.is(scaled(-i, i), -0) + " ";
console.log(out);
