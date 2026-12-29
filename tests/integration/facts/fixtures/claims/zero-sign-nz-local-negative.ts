// `p` is `a * n`, `-0` for a = 0 and n = -1; its uses are an int32 compare,
// `p & 7` and `1 / p`, so the facts keep `p` a Number. Under
// PERRY_FACTS_SABOTAGE=zerosign-nz the product loses its `-0` bit and `p` is
// claimed an int32 that is never `-0`: the local's witness must reject it.
const n = process.argv.length > 100 ? 1 : -1;
let out = "";
for (let i = 0; i < 3; i++) {
  const a = i & 1;
  const p = a * n;
  out += (p === 0 ? String(1 / p) : String(p & 7)) + " ";
}
console.log(out);
