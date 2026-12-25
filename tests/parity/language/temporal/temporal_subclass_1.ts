// Regression test for #5587: subclassing a `Temporal.<Type>` constructor must produce an instance
// that carries the Temporal brand, so the inherited prototype methods / accessor getters dispatch
// and `instanceof` resolves.
const constructArgs = [0, 0, 0, -4, -5, -6, -7, -987, -654, -321];

// Mirror TemporalHelpers.checkSubclassingIgnored's MySubclass shape.
let called = 0;
class MySubclass extends Temporal.Duration {
  constructor() {
    ++called;
    super(...constructArgs);
  }
}

const instance = new MySubclass();
console.log("called:", called);                       // 1
console.log("instanceof:", instance instanceof Temporal.Duration);  // true
console.log("days:", (instance as any).days);         // -4 (inherited getter)

// The method under test returns a BASE Temporal.Duration, never a subclass.
const result = (instance as any).abs();
console.log("result-proto:",
  Object.getPrototypeOf(result) === Temporal.Duration.prototype);   // true
console.log("result-not-sub:",
  Object.getPrototypeOf(result) !== MySubclass.prototype);          // true
console.log("abs-days:", result.days);                // 4
console.log("abs-str:", result.toString());           // P4DT5H6M7.987654321S

// Computed-key method call (the helper uses instance[method](...)).
const m = "negated";
const neg = (instance as any)[m]();
console.log("neg-days:", neg.days);                   // 4

// The subclass constructor is called exactly once across all of the above.
console.log("called-final:", called);                 // 1
