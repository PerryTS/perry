// Regression: a class-expression binding used *only* as the RHS of `instanceof` inside a function
// evaluated to `undefined`.
const C: any = class {};
function fn() { console.log(({}) instanceof C, (new C()) instanceof C); }
fn();
