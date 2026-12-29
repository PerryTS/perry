// An own `length` shadows the intrinsic accessor. The negative control
// `ownermeta` claims the array still answers with its extent.
function count(d: Uint8Array): number {
  let n = 0;
  for (let i = 0; i < d.length; i++) n += d[i] + 1;
  return n;
}
const a = new Uint8Array(8);
Object.defineProperty(a, "length", { value: 3 });
console.log(count(a));
