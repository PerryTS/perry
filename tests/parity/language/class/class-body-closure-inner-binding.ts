// Inside a class body its name is the inner binding, which is initialized while
// the static elements run: also in a closure of the body, and in the copies of it
// that the compiler makes in the functions that call the method.
const t = (f: () => any): string => { try { return String(f()); } catch (e) { return (e as Error).name; } };
class A { v = 1; static make() { return (() => new A().v)(); } static x = t(() => A.make()); }
class B { v = 2; static make() { return [0].map(() => new B().v)[0]; } static x = B.make(); }
class C { static n = 3; static make() { return (() => C.n)(); } static x = C.make(); }
class D { v = 4; static make() { return (() => (() => new D().v)())(); } static x = D.make(); }
class E { v = 5; static make = () => (() => new E().v)(); static x = E.make(); }
class G { v = 6; run() { return (() => new G().v)(); } static x = new G().run(); }
function a() { return A.make(); } function b() { return B.make(); } function c() { return C.make(); } function d() { return D.make(); } function e() { return E.make(); } function g() { return new G().run(); }
console.log(A.x, B.x, C.x, D.x, E.x, G.x, "|", a(), b(), c(), d(), e(), g());
