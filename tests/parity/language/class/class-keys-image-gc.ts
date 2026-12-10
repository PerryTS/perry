// R-CLASS-KEYS-IMAGE under a scheduled moving GC: literals and class
// instances whose keys lists are image constants are born inside an
// allocating loop and read back after it.
class Pair { left = 0; right = ""; }
let keep: any = null, lit: any = null, pair: any = null, other: any = null;
for (let i = 0; i < 400000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i === 10) {
    lit = { alpha: i, beta: "b" + i, gamma: [i] };
    pair = new Pair();
    pair.left = i;
    pair.right = "r" + i;
    other = { alpha: "x", beta: i, gamma: null };
  }
}
console.log(Object.keys(lit).join(","), lit.alpha, lit.beta, lit.gamma[0]);
console.log(Object.keys(pair).join(","), pair.left, pair.right);
console.log(Object.keys(other).join(","), JSON.stringify(other));
const again = { alpha: 1, beta: 2, gamma: 3 };
console.log(Object.keys(again).join(","), "last", keep.v);
