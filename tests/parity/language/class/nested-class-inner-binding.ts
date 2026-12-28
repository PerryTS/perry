// Inside a class body its name is the inner binding, which is initialized while
// the static elements run: also in a class nested in the body, at any depth.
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
console.log(out.join(" "), "|", N.x, O.x, P.x, Q.x);
