// `x` receives `i * -1` (`-0` for i = 0); `x * s`, with `s` a non-integer
// Number, is stored in a field that `Object.is` reads. The product's result
// is ⊤, so it passes `x`'s zero-sign demand on and `x` stays a Number. Under
// PERRY_FACTS_SABOTAGE=zerosign-top the product absorbs it: `x` is I32 by
// tolerance and the field holds +0. The absorb witness at `x * s` must
// report the false claim.
class P {
  v = 1;
}
const p = new P();
const s = process.argv.length > 100 ? 0.25 : 0.5;
function put(x: number): void {
  if ((x | 0) !== 7) p.v = x * s;
}
let out = "";
for (let i = 0; i < 3; i++) {
  put(i * -1);
  out += Object.is(p.v, -0) + " ";
}
console.log(out);
