// `super` in a constructor, a field initializer or an arrow of them reads the
// home of the class evaluation being constructed, wherever the `new` stands.
const t = (n: string, f: () => any) => { try { console.log(n, JSON.stringify(f())); } catch (e: any) { console.log(n, e.name, e.message); } };
class X { v() { return 10; } static v() { return 20; } get g() { return 11; } static get g() { return 21; } p: any; constructor(p = 1) { this.p = p; } }
class C extends X { x = super.v(); g2 = super.g; a = () => super.v(); }
class D { static m() { return new C().x; } static n() { const c = new C(); return [c.x, c.g2, c.a(), c.p]; } static o() { const c = new C(); return c.x; } static f = new C().x; static r: any; static { D.r = new C().x; } static async z() { await 1; return new C().x; } static get q() { return new C().x; } static deep() { return new E().y; } static back() { const r = [new C().x, super.toString === Object.prototype.toString, this === D]; return r; } }
class E extends C { y: any; z = [super.v(), this.x]; constructor() { super(); this.y = [super.v(), super.g, this.z]; } v() { return 99; } }
class F extends X { static v() { return [new C().x, super.v()]; } static w() { const c = new C(); const s = super.v(); return [c.x, s, super.g]; } }
t("m", () => D.m()); t("n", () => D.n()); t("o", () => D.o()); t("f", () => [D.f, D.r, D.q]); t("deep", () => D.deep()); t("back", () => D.back()); t("F", () => [F.v(), F.w()]);
const mk = (B: any, s: number) => class extends B { q: any; f = super.v(); constructor() { super(); this.q = super.v() + s; } m() { return super.v() + s; } arrow = () => super.v(); };
class B1 { v() { return 1; } } class B2 { v() { return 100; } }
const K1: any = mk(B1, 1), K2: any = mk(B2, 1);
const all = (k: any) => [k.q, k.f, k.m(), k.arrow()];
t("K", () => [all(new K1()), all(new K2()), all(new K1())]);
const mk2 = (B: any) => class extends B { v() { return super.v() + 1; } x = super.v(); y = super.g; set1() { super.zz = 1; return (this as any).zz; } c: any; constructor() { super(); this.c = super["v"](); } static s() { return super.sv(); } static t = super.sv?.(); };
class S1 { v() { return 1; } get g() { return "g1"; } static sv() { return "s1"; } } class S2 { v() { return 100; } get g() { return "g2"; } static sv() { return "s2"; } }
const L1: any = mk2(S1), L2: any = mk2(S2), L3: any = mk2(L1), L4: any = mk2(L2);
const all2 = (K: any) => { const k = new K(); return [k.x, k.y, k.c, k.v(), k.set1(), K.s(), K.t]; };
t("L", () => [L1, L2, L3, L4, L1].map(all2));
function mk3(B: any) { class Z extends B { q = super.v(); r: any; constructor() { super(); this.r = super.v(); } } return Z; }
t("decl", () => [mk3(B1), mk3(B2)].map((Z: any) => { const z: any = new Z(); return [z.q, z.r]; }));
t("nested", () => { const M: any = mk3(B1), N: any = mk3(B2); class P extends M { w: any; constructor() { super(); this.w = [new N().r, super.v()]; } } const p: any = new P(); return [p.q, p.r, p.w]; });
t("sub", () => { class P2 extends K2 { n = new K1().q; } const p: any = new P2(); return [p.q, p.f, p.n, p.m()]; });
t("reflect", () => { const r: any = Reflect.construct(K2, [], K1); return [r.q, r.f]; });
t("noctor", () => { const mk = (B: any) => class extends B { x = super.v(); }; const A: any = mk(B1), B: any = mk(B2); return [new A().x, new B().x, new A().x]; });
t("setproto", () => { const A: any = mk(B1, 0); Object.setPrototypeOf(A.prototype, B2.prototype); return new A().q; });
t("throwing", () => { const mk = (B: any) => class extends B { x: any; constructor(n: number) { super(); if (n) { try { new (this.constructor as any)(0); throw 1; } catch {} } this.x = super.v(); } }; const A: any = mk(B1), B: any = mk(B2); return [new A(1).x, new B(1).x]; });
class H { v() { return -1; } m() { return new C().x; } m2() { const c = new C(); return [c.x, c.g2, c.a()]; } arr() { return [1].map(() => new C().x); } arr2 = () => { const c = new C(); return c.x; }; sup() { return [super.toString === Object.prototype.toString, new C().x]; } h = new C().x; }
t("inst", () => { const h = new H(); return [h.m(), h.m2(), h.arr(), h.arr2(), h.sup(), h.h]; });
t("arrow", () => { const k = 5; const f = (n: number) => new C().x + n + k; const g2 = (n: number) => { const c = new C(); return c.x + c.g2 + n + k; }; return [f(1), g2(1)]; });
class St extends C { static s = 1; static make() { const o = new St(); return [o.w, o.q(), super.v()]; } w: any; constructor() { super(); this.w = [super.v(), super.g, this.x]; super.nn = 4; } q() { return [super.v(), (this as any).nn]; } }
t("St", () => St.make());
t("fnclass", () => { const mkA = (n: number) => { class A { v() { return n; } } class B extends A { x: any; constructor() { super(); this.x = super.v(); } y = super.v(); } return B; }; const P = mkA(1), Q = mkA(2); return [new P().x, new Q().x, new P().y, new Q().y]; });
t("selfnew", () => { const mk = (B: any) => { class Z extends B { x: any; n: any; constructor(n: number) { super(); if (n) this.n = new Z(n - 1).x; this.x = super.v(); } static make() { return new Z(1); } dup() { return new Z(0).x; } } return Z; }; const A: any = mk(B1), B: any = mk(B2); return [new A(1), new B(1), A.make(), B.make(), new A(0).dup(), new B(0).dup()]; });
t("callother", () => { const mk = (B: any) => class extends B { x: any; m() { return super.v(); } constructor(o: any) { super(); this.x = [super.v(), o ? o.m() : 0, o ? (this as any).m.call(o) : 0, super.v()]; } }; const A: any = mk(B1), B: any = mk(B2); const a = new A(), b = new B(); return [new A(b).x, new B(a).x]; });
t("spread", () => { const mk = (B: any) => class extends B { x: any; constructor(...a: any[]) { super(); this.x = super.sum(...a); } }; class U { sum(...a: number[]) { return a.length; } } class W { sum(...a: number[]) { return -a.length; } } return [new (mk(U) as any)(1, 2).x, new (mk(W) as any)(1, 2).x]; });
D.z().then((v) => console.log("z", v));

// The first evaluation, constructed inside the constructor of a later one.
function nest(Base: any, other?: any): any {
  return class Nested extends Base {
    inner: any = other ? new other() : null;
    kind = super.v();
  };
}
class Named1 { name = "one"; v() { return "v1"; } }
class Named2 { name = "two"; v() { return "v2"; } }
const first = nest(Named1);
const second = nest(Named2, first);
const outer = new (nest(Named1, second))();
console.log(outer.name, outer.kind, outer.inner.name, outer.inner.kind);
console.log(outer.inner.inner.name, outer.inner.inner.kind);
