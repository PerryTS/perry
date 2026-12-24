// Regression test for #4972: a derived class with NO user-written constructor whose method bodies
// capture an enclosing-scope local threw "Must call super constructor in derived class before
// accessing 'this'" at construction time (`test-http-client-readable`).
// The minimal non-http repro the issue asks for: a function-nested derived class whose method
// captures an enclosing-fn local. The synthesized capture ctor must call `super()` so (a)
// construction doesn't throw and (b) the user parent's ctor body actually runs (`this.p = 1`).
function make() {
  const v = 42;
  class P {
    p: number;
    constructor() {
      this.p = 1;
    }
  }
  class C extends P {
    m() {
      return v;
    }
  }
  return new C();
}
const c = make();
console.log('parent-ctor', c.p);
console.log('capture', c.m());
