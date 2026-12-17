// `f` receives `(i & 1) * n`, `-0` for i even and n = -1, and its uses are
// an int32 compare, `x & 7` and `1 / x`: the facts keep `x` a Number. Under
// PERRY_FACTS_SABOTAGE=zerosign-nz a product's interval loses its `-0` bit,
// so `x` is claimed an int32 that is never `-0` and its typed slot turns `-0`
// into 0. `t` is tolerated (a `-0` only `t | 0` reads), so the program holds
// a tolerated node: the argument witness must still reject `-0` for `x`
// (VFZERO1: the tolerance is per slot).
function f(x: number): string {
  return x === 0 ? String(1 / x) : String(x & 7);
}
const n = process.argv.length > 100 ? 1 : -1;
let out = "";
for (let i = 0; i < 3; i++) {
  const t = -(i & 1);
  out += f((i & 1) * n) + ((t | 0) === 0 ? "." : ":") + " ";
}
console.log(out);
