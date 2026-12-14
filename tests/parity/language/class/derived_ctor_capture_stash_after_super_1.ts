// Regression test: a derived class declared inside a function (so it captures enclosing locals)
// whose `super()` call is not its own statement.
const mod: any = {};
(function (exports: any) {
  const shared = { tag: "outer" };
  const helper = (x: any) => x + 1;
  class Base {
    constructor(opts: any) { (this as any).definition = opts.definition; }
  }
  class Derived extends Base {
    constructor({ definition: r, name: n }: any) {
      super({ definition: r }), (this as any).name = n, (this as any).tag = shared.tag, (this as any).h = helper(1);
    }
    describe() { return `${shared.tag}/${helper(2)}`; }
  }
  exports.Derived = Derived;
})(mod);
const inst = new mod.Derived({ definition: "d", name: "x" });
console.log(inst.definition, inst.name, inst.tag, inst.h, inst.describe());
