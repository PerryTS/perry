// `g` returns `a * n`, `-0` for a = 0 and n = -1; the caller reads the
// result with an int32 compare, `& 7` and `1 /`, so the facts keep it a
// Number. Under PERRY_FACTS_SABOTAGE=zerosign-nz the product loses its `-0`
// bit and `g`'s result is claimed an int32 that is never `-0`: the return
// witness must reject the `-0` (VFZERO1: per-slot tolerance of the result;
// `t` is a tolerated node elsewhere in the program).
function g(a: number, n: number): number {
  return a * n;
}
const n = process.argv.length > 100 ? 1 : -1;
let out = "";
for (let i = 0; i < 3; i++) {
  const t = -(i & 1);
  out += (g(i & 1, n) === 0 ? String(1 / g(i & 1, n)) : String(g(i & 1, n) & 7)) + ((t | 0) === 0 ? "." : ":") + " ";
}
console.log(out);
