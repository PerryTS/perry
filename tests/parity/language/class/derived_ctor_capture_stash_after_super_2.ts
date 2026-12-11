// Regression test: a derived class declared inside a function (so it captures enclosing locals)
// whose `super()` call is not its own statement.
const shared = { tag: "outer" };
function make(e: any) {
  class Base { constructor() { (this as any).base = 1; } }
  class Derived extends Base {
    constructor(e: any) {
      var q;
      if (super(), (this as any).count = 0, (this as any).tag = shared.tag, !e) { q = 1; }
      (this as any).q = q;
    }
    readTag() { return shared.tag; }
  }
  return new Derived(e);
}
const a = make(undefined) as any;
const b = make(5) as any;
console.log(a.base, a.count, a.tag, a.q, a.readTag(), b.q);
