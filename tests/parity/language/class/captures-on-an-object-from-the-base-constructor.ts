// An object that a base constructor made with Object.create belongs to the
// evaluation whose prototype it inherits from.
class Repl { constructor() { return Object.create(new.target.prototype); } }
function make(k: string) { class A extends (Repl as any) { r() { return k; } } return A; }
function make2(k: string, Base: any) { let n = 10; class B extends Base { m1() { return ++n; } static st(o: any) { return k + o.m1() + "/" + n; } } return B as any; }
const A1 = make("a"), A2 = make("b"), A3 = make("e"); const B1 = make2("c", A1), B2 = make2("d", B1), B3 = make2("f", A3);
console.log(B3.st(new B1())); console.log(B1.st(new B3())); console.log(B2.st(new B1())); console.log(B3.st(new B2()), B1.st(new B1()));
{
const run = (Root: any) => {
  function inner(k: string) { class A extends Root { r() { return k; } } return A; }
  function make(Base: any, n: number) { class B extends Base { m() { return ++n; } static st(o: any) { return [n, o.m(), n].join(); } } return B as any; }
  const A1 = inner("a"), A2 = inner("b"), A3 = inner("c");
  const X = make(A1, 10), Y = make(A3, 20), Z = make(X, 30);
  for (const [n, K, o] of [["X Y", X, new Y()], ["Y X", Y, new X()], ["X Z", X, new Z()], ["Y Z", Y, new Z()], ["Z X", Z, new X()], ["Z Y", Z, new Y()]] as any) console.log(n, K.st(o), o.r());
};
run(class {}); run(Repl);
}
