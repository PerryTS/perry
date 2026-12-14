// Regression test: a derived class declared inside a function (so it captures enclosing locals)
// whose `super()` call is not its own statement.
const mod: any = {};
(function (exports: any) {
  const shared = { tag: "outer" };
  class Base { constructor() { (this as any).base = 1; } }
  class Derived extends Base {
    constructor() {
      super();
      (this as any).seen = this.read();
    }
    read() { return shared.tag; }
  }
  exports.Derived = Derived;
})(mod);
const inst = new mod.Derived();
console.log(inst.base, inst.seen);
