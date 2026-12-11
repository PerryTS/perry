// Regression: a class-expression binding used *only* as the RHS of `instanceof` inside a function
// evaluated to `undefined`.
const Klass: any = class {};
const check = (v: any) => v instanceof Klass;
console.log(check({}), check(new Klass()));
[1, 2].forEach(() => { if (({}) instanceof Klass) console.log("unreachable"); });
console.log("done");
