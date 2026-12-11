// Regression test for #5587: subclassing a `Temporal.<Type>` constructor must produce an instance
// that carries the Temporal brand, so the inherited prototype methods / accessor getters dispatch
// and `instanceof` resolves.
class MyDate extends Temporal.PlainDate {
  constructor() {
    super(2021, 7, 20);
  }
}

const d = new MyDate();
console.log("instanceof:", d instanceof Temporal.PlainDate);   // true
console.log("year:", (d as any).year);                         // 2021
console.log("month:", (d as any).month);                       // 7
console.log("day:", (d as any).day);                           // 20

// add() returns a base PlainDate, not the subclass.
const later = (d as any).add({ days: 12 });
console.log("add-proto:",
  Object.getPrototypeOf(later) === Temporal.PlainDate.prototype);  // true
console.log("add-day:", later.day);                            // 1 (Aug 1)
console.log("add-month:", later.month);                        // 8
