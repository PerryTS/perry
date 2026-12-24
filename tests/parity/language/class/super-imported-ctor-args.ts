// super(...) to a constructor of another module passes the arguments as that
// constructor takes them: rest and arguments as arrays, the rest by position.
import Dflt, { R, R1, RArr, Args, Args1, Def, Plain, Mid, MidNo, Join, Sum, Des, Count, Meth, mix } from "./fixtures/super_ctor_parents.ts";
import * as L from "./fixtures/super_ctor_parents.ts";
const log = (n: string, ...v: any[]) => console.log(n, ...v.map((x) => JSON.stringify(x) ?? "undefined"));
function* gen() { yield 1; yield 2; yield 3; }
const arr = [4, 5];
class A1 extends R { constructor() { super(1, 2, 3); } } log("fixed", new A1().n);
class A2 extends R { constructor() { super(); } } log("none", new A2().n);
class A3 extends R { constructor() { super(...arr); } } log("spread", new A3().n);
class A4 extends R { constructor() { super(0, ...gen(), 9); } } log("gen", new A4().n);
class A5 extends R { } log("implicit", (new (A5 as any)(1, 2)).n);
class A6 extends R { constructor(...q: any[]) { super(...q); } } log("forward", new A6(1, 2, 3, 4).n);
class B1 extends R1 { constructor() { super("a", 2, 3); } } { const o = new B1(); log("r1", o.a, o.n, o.r); }
class B2 extends R1 { constructor() { super("a"); } } { const o = new B2(); log("r1none", o.a, o.n, o.r); }
class C1 extends RArr { constructor() { super("x", "y"); } } { const o = new C1(); log("arr", o.r, o.first(), o.r.length); }
class D1 extends Args { constructor() { super(...(["f", 2] as unknown as [])); } } { const o = new D1(); log("args spread", o.n, o.f); }
class D2 extends (Args as any) { constructor() { super("f", 2, 3); } } { const o: any = new D2(); log("args", o.n, o.f); }
class D3 extends Args1 { constructor() { super("p"); } } { const o = new D3(); log("args1", o.a, o.n); }
class E1 extends Def { constructor() { super(); } } { const o = new E1(); log("def", o.a, o.b); }
class E2 extends Def { constructor() { super(3); } } { const o = new E2(); log("def3", o.a, o.b); }
class F1 extends Plain { constructor() { super(1, "two"); } } { const o = new F1(); log("plain", o.a, o.b); }
class F2 extends Plain { constructor() { super(...([5, 6] as [any, any])); } } { const o = new F2(); log("plain spread", o.a, o.b); }
class G1 extends Mid { constructor() { super(1, 2); } } { const o = new G1(); log("mid", o.n, o.m); }
class G2 extends MidNo { constructor() { super(1, 2); } } { const o = new G2(); log("midno", o.n, o.m); }
class G3 extends G2 { g = 1; } class G4 extends G3 { constructor() { super(); this.g += this.n; } } log("levels", new G4().g, new G4().n);
class H1 extends Join { constructor() { super("a", "b", "c"); } } log("join", new H1().s);
class H2 extends Sum { constructor() { super(1, 2, 3.5); } } log("sum", new H2().t);
class I1 extends Des { constructor() { super({ x: 1 }, [2]); } } { const o = new I1(); log("des", o.x, o.y); }
class J1 extends Count { constructor() { super(1, 2); } } log("count", new J1().n, new J1().n, Count.made);
class K1 extends Dflt { constructor() { super(1, 2, 3); } } log("default import", new K1().n);
class K2 extends L.R { constructor() { super(1, 2, 3); } } log("namespace", new K2().n);
class K3 extends L.R1 { constructor() { super(1, 2, 3); } } log("namespace r1", new K3().a, new K3().n);
class M1 extends mix(R) { constructor() { super(1, 2); } } log("mixin", (new M1() as any).n, (new M1() as any).k);
class N1 extends Meth { set(...r: any[]) { return super.set(1, ...r, 2); } go() { return super.set(1, 2, 3); } } { const o = new N1(); log("method", o.set(5).n, o.go().n); }
const RR = R; class O1 extends RR { constructor() { super(1, 2, 3); } } log("alias", new O1().n);
class P1 extends R { constructor() { const f = () => super(1, 2, 3); f(); } } log("arrow super", new P1().n);
class Q1 extends R { constructor(b: boolean) { if (b) super(1); else super(1, 2); } } log("two supers", new Q1(true).n, new Q1(false).n);
log("direct", new R(1, 2, 3).n, new R1(1, 2, 3).n, Reflect.construct(R, [1, 2, 3, 4]).n, new (R as any)(...arr).n);
