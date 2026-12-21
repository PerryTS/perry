// `x` receives `-i`, `-0` for i = 0, and `x * 3000000000` is `-0` for it,
// which `Object.is` observes: the facts keep `x` a Number. Under
// PERRY_FACTS_SABOTAGE=zerosign-nz the product is claimed never `-0`, so `x`
// is I32 by tolerance and its slot holds 0. The product is past int32: it is
// computed as an exact i64 chain, whose 0 would answer `false`. The absorb
// witness at the chain's operation must report the false claim.
function scaled(x: number): number {
  return (x | 0) === 7 ? 1 : x * 3000000000;
}
let out = "";
for (let i = 0; i < 3; i++) out += Object.is(scaled(-i), -0) + " ";
console.log(out);
