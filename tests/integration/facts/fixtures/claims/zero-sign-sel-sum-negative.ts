// `zero-sign-sel-exact-negative` where the sum hides the sign: no value is
// wrong, but the claim "no use of `x` observes the sign of a zero" is
// (PERRY_FACTS_SABOTAGE=zerosign), and the exact chain of the compare has the
// only read of `x` below a `Math.max`.
function over(x: number, y: number): number {
  return Math.max(x, y - 3000000000) + 3000000000 > 2999999999 ? 1 : 2;
}
let out = "";
for (let i = 0; i < 3; i++) out += over(-i, i) + " ";
console.log(out);
