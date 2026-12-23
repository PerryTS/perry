// Each evaluation of a class expression is a class of its own, also when the
// factory's calls are inlined into one block.
{
  const make = () =>
    class {
      v = 1;
    };
  const A: any = make();
  const B: any = make();
  const a = new A();
  const b = new B();
  console.log(A === B, a instanceof A, a instanceof B, b instanceof B, b instanceof A);
  console.log(Object.getPrototypeOf(b) === B.prototype, b.constructor === B, a.constructor === A);
  A.prototype.mark = "a";
  console.log(a.mark, b.mark, "mark" in b, new B().mark);
}
{
  const only = () => class { v = 2; };
  const C: any = only();
  const c = new C();
  console.log(c.v, c instanceof C, c.constructor === C);
}
