// Regression test for #5587: subclassing a `Temporal.<Type>` constructor must produce an instance
// that carries the Temporal brand, so the inherited prototype methods / accessor getters dispatch
// and `instanceof` resolves.
const D = Temporal.Duration;
class X extends D {
  constructor() {
    super(1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
  }
}
const x = new X();
console.log("instanceof:", x instanceof Temporal.Duration);   // true
console.log("days:", (x as any).days);                        // 4
console.log("abs-proto:",
  Object.getPrototypeOf((x as any).abs()) === Temporal.Duration.prototype);  // true
