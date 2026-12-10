// Regression: a class-expression binding used *only* as the RHS of `instanceof` inside a function
// evaluated to `undefined`.
const H: any = class { static [Symbol.hasInstance](v: any) { return v === 7; } };
const P1: any = class {};
const P2: any = class {};
function sync() {
  console.log("H", 7 instanceof H, 8 instanceof H);
  console.log("P1", ({}) instanceof P1, "P2", ({}) instanceof P2);
}
sync();
(async () => {
  console.log("async-H", 7 instanceof H);
  console.log("async-P1", ({}) instanceof P1);
})();
