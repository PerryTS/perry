// `zero-sign-exact-negative` where the flagged product is a leaf's operation
// inside a longer exact chain with two converted operands, compared as
// integers: `x * 3000000000` (`-0` for x = -0) is the left side of the `+`,
// so the sum is 0 and only the witness at the product sees the false claim
// (PERRY_FACTS_SABOTAGE=zerosign-nz). The `Object.is` observes the sign.
function scaled(x: number, y: number): number {
  const big = x * 3000000000 + (y | 0) > 5000000000;
  return big ? 1 : x * 3000000000;
}
let out = "";
for (let i = 0; i < 3; i++) out += Object.is(scaled(-i, i), -0) + " ";
console.log(out);
