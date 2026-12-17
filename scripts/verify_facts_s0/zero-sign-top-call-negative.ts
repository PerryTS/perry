// `x` receives `i * -1`, `-0` for i = 0, and its uses are `x | 0` and
// `x * 0.5`, which `half` returns to `Object.is`. A product with a ⊤ result
// (0.5 is no integer) passes `x`'s zero-sign demand on, so the facts keep `x`
// a Number and `Object.is(half(-0), -0)` is true. Under
// PERRY_FACTS_SABOTAGE=zerosign-top the ⊤ product absorbs the sign: `x` is
// I32 by tolerance, its slot holds 0 and the call returns +0. The absorb
// witness at `x * 0.5` (VFZERO1) must report the false claim.
function half(x: number): number {
  return (x | 0) === 7 ? 1 : x * 0.5;
}
let out = "";
for (let i = 0; i < 3; i++) out += Object.is(half(i * -1), -0) + " ";
console.log(out);
