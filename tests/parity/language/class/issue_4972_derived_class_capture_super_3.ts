// Regression test for #4972: a derived class with NO user-written constructor whose method bodies
// capture an enclosing-scope local threw "Must call super constructor in derived class before
// accessing 'this'" at construction time (`test-http-client-readable`).
// Guard: a non-derived class with captures keeps its plain synthesized ctor (no super() seeded —
// `Expr::SuperCall` outside a heritage context is a soft no-op, but the base-class path shouldn't
// change at all).
function make() {
  const tag = 'hello';
  class Plain {
    m() {
      return tag;
    }
  }
  return new Plain();
}
console.log('base', make().m());
