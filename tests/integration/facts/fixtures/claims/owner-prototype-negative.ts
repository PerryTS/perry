// An array whose [[Prototype]] was replaced reads `length` from the new one.
// The negative control `ownermeta` claims it is still the intrinsic.
function count(d: Uint8Array): number {
  let n = 0;
  for (let i = 0; i < d.length; i++) n += d[i] + 1;
  return n;
}
const a = new Uint8Array(8);
Object.setPrototypeOf(a, Object.create(Uint8Array.prototype, { length: { value: 3 } }));
console.log(count(a));
