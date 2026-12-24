// Regression test for #5587: subclassing a `Temporal.<Type>` constructor must produce an instance
// that carries the Temporal brand, so the inherited prototype methods / accessor getters dispatch
// and `instanceof` resolves.
class AvoidGettersDate extends Temporal.PlainDate {
  // Throw so that any call to this getter causes an observable failure —
  // compare() must use internal slots and never invoke this accessor.
  get year() { throw new Error("year accessor must not be called by compare()"); }
}

const a = new AvoidGettersDate(2000, 5, 2);
const b = new Temporal.PlainDate(2006, 3, 25);
console.log("instanceof:", a instanceof Temporal.PlainDate);  // true
// compare() must use internal slots, NOT the overridden .year getter
const cmp = Temporal.PlainDate.compare(a, b);
console.log("compare:", cmp);  // -1 (2000 < 2006)
