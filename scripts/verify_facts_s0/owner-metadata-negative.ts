// `a.length` as a loop bound is the owner's length only while no `length`
// shadows the intrinsic accessor. The negative control `ownermeta` claims
// that for every program.
Object.defineProperty(Float64Array.prototype, "length", { get() { return 3; } });
const a = new Float64Array(8);
let s = 0;
for (let i = 0; i < a.length; i++) {
  a[i] = i + 1;
  s += a[i];
}
console.log(s);
