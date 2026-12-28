// The owner is born with one of two lengths, so the facts hold a minimum
// (8) and no exact length. The negative control `ownerexact` claims the
// minimum as the exact length: the region would stop at 8 of 16 elements.
const a = new Float64Array(process.argv.length > 100 ? 8 : 16);
let s = 0;
for (let i = 0; i < a.length; i++) {
  a[i] = i;
  s += a[i];
}
console.log(s);
