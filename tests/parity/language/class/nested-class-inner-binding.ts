// Inside a class body its name is the inner binding, which is initialized while
// the static elements run: also in a class or a function nested in the body, at any
// depth. A function outside the body reads the outer binding, which is not.
const t = (f: () => any): string => { try { return String(f()); } catch (e) { return (e as Error).name; } };
const out: string[] = [];
class A { static make() { class D { static go() { return class extends A {}; } } return D.go(); } static x = t(() => typeof A.make()); }
class B { v = 1; static make() { class D { static go() { return new B().v; } } return D.go(); } static x = t(() => B.make()); }
class C { static n = 2; static make() { class D { static go() { return C.n; } } return D.go(); } static x = t(() => C.make()); }
class E { v = 3; static make() { class D { static go() { class F { static go() { return new E().v; } } return F.go(); } } return D.go(); } static x = t(() => E.make()); }
class G { v = 4; static make() { class D { static go() { class F { static go() { class H extends G {} return new H().v; } } return F.go(); } } return D.go(); } static x = t(() => G.make()); }
class I { v = 5; static x = ""; static { class D { static go() { return new I().v; } } I.x = t(() => D.go()); } }
class J { v = 6; static x = ""; static { class D extends J { w = 1; } I.x += ""; J.x = t(() => new D().v); } }
class K { v = 7; static make() { return new (class { go() { return new K().v; } })().go(); } static x = t(() => K.make()); }
class L { v = 8; static make() { const D = class { go() { return new L().v; } }; return new D().go(); } static x = t(() => L.make()); }
class M { v = 9; static make() { class D { q = new M().v; } return new D().q; } static x = t(() => M.make()); }
out.push(A.x, B.x, C.x, E.x, G.x, I.x, J.x, K.x, L.x, M.x);
const N = class Inner { v = 1; static make() { class D { static go() { return new Inner().v; } } return D.go(); } static x = t(() => Inner.make()); };
const O = class Inner { static n = 2; static make() { class D { static go() { return Inner.n; } } return D.go(); } static x = t(() => Inner.make()); };
const P = class Inner { v = 3; static make() { class D extends Inner {} return new D().v; } static x = t(() => Inner.make()); };
const Q = class Inner { v = 4; static x = ""; static { class D { static go() { return new Inner().v; } } this.x = t(() => D.go()); } };
class R { v = 10; static make() { function f() { return new R().v; } return f(); } static x = t(() => R.make()); }
class S { static make() { function f() { return class extends S {}; } return typeof f(); } static x = t(() => S.make()); }
class T { static n = 12; static make() { function f() { function g() { return T.n; } return g(); } return f(); } static x = t(() => T.make()); }
class U { v = 13; static x = ""; static { function f() { class D { static go() { return new U().v; } } return D.go(); } U.x = t(f); } }
class W { v = 14; static make() { function* f() { yield new W().v; } return [...f()][0]; } static x = t(() => W.make()); }
class X { v = 15; run() { function f() { return new X().v; } return f(); } static x = t(() => new X().run()); }
class Y { v = 16; static make() { function f() { return (() => new Y().v)(); } return f(); } static x = t(() => Y.make()); }
class AA { static n = 17; static make() { function f() { return [0].map(() => AA.n)[0]; } return f(); } static x = t(() => AA.make()); }
class BB { v = 18; read() { return new BB().v; } static x = t(() => { const o = new BB(); return o.read(); }); }
function outer() { const o = new BB(); let sum = 0; for (let i = 0; i < 2; i++) sum += o.read(); return sum; }
const V = class Inner { v = 5; static make() { function f() { return new Inner().v; } return f(); } static x = t(() => Inner.make()); };
const Z = class Inner { static n = 6; static make() { function f() { return () => Inner.n; } return f()(); } static x = t(() => Inner.make()); };
console.log(R.x, S.x, T.x, U.x, W.x, X.x, Y.x, AA.x, BB.x, outer(), "|", V.x, Z.x);
class Late { v = 1; static direct = t(outside); static copied = t(() => outside()); static nested = t(() => { function f() { return outside(); } return f(); }); }
function outside() { return new Late().v; }
console.log(Late.direct, Late.copied, Late.nested, t(outside));
console.log(out.join(" "), "|", N.x, O.x, P.x, Q.x);
// A generator in the body calls a function outside it, which reads the outer binding.
class Ga { static make() { function* f() { const c = kind(); yield c; } return [...f()][0]; } static x = t(() => Ga.make()); }
function kind() { return typeof Ga; }
const Gb = class Inner { static n = 6; static make() { function* f() { const v = readGb(); yield v; } return [...f()][0]; } static x = t(() => Inner.make()); };
function readGb() { return Gb.n; }
class Gc { static n = 7; static make() { function* f() { yield Gc.n; } return [...f()][0]; } static x = t(() => Gc.make()); }
console.log(Ga.x, Gb.x, Gc.x, "|", kind(), readGb());
