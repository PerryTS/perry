// `zero-sign-sel-exact-negative` where every operand is an int32: the
// `Math.min` is a selection inside an i32 chain. ToInt32 hides the sign, but
// the claim about `x` is false (PERRY_FACTS_SABOTAGE=zerosign) and the witness
// at the nested `Math.min` must report it.
function low(x: number, y: number): number {
  return (Math.min(x, y) * 3000) | 0;
}
let out = "";
for (let i = 0; i < 3; i++) out += low(-i, i) + " ";
console.log(out);
