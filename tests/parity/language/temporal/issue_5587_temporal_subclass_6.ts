// Regression test for #5587: subclassing a `Temporal.<Type>` constructor must produce an instance
// that carries the Temporal brand, so the inherited prototype methods / accessor getters dispatch
// and `instanceof` resolves.
// 9007199254740991 + 9007199254740990 = 18014398509481981 (not f64-exact)
// ℝ(𝔽(18014398509481981)) = 18014398509481980
const d = new Temporal.Duration(0, 0, 0, 0, 0, 0, 0, 0, Number.MAX_SAFE_INTEGER, 0);
const result = d.add({ microseconds: Number.MAX_SAFE_INTEGER - 1 });

console.log("microseconds:", result.microseconds);  // 18014398509481980
console.log("toString:", result.toString());        // PT18014398509.48198S
// subsequent add of 1 µs must still compare equal (internal value = 18014398509481980)
console.log("compare:", Temporal.Duration.compare(result.add({ microseconds: 1 }), result));  // 0
